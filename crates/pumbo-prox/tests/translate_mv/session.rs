//! One client from its join to its kick, and what it must see on the way.

use super::*;

/// One client: joins, plays, visits `visits` in order with `/server` (8 s on
/// each) and waits for the kick.
pub(super) async fn session(
    addr: SocketAddr,
    protocol: i32,
    joined: tokio::sync::mpsc::Sender<i32>,
    visits: Vec<String>,
) -> Outcome {
    let mut o = Outcome {
        protocol,
        ..Outcome::default()
    };
    let module = module(protocol);
    let tables = pumbo_data::tables(ProtocolVersion(protocol)).unwrap();
    let states = tables.block_state_count() as usize;
    let biomes = pumbo_data::synced(ProtocolVersion(protocol))
        .unwrap()
        .unwrap()
        .registry("worldgen/biome")
        .unwrap()
        .entries
        .len();
    let id = |name: &str| {
        tables
            .packet_id(Phase::Play, Direction::Serverbound, name)
            .unwrap()
    };
    let cb = |name: &str| tables.packet_id(Phase::Play, Direction::Clientbound, name);
    let (chunk_id, position_id, batch_id) = (
        cb("level_chunk_with_light"),
        cb("player_position"),
        cb("chunk_batch_finished"),
    );
    let (info_id, info_remove_id, add_entity_id) = (
        cb("player_info_update"),
        cb("player_info_remove"),
        cb("add_entity"),
    );
    let block_entity_id = cb("block_entity_data");
    let block_update_id = cb("block_update");
    let (ack_id, attributes_id) = (cb("block_changed_ack"), cb("update_attributes"));
    let attribute_names = tables.registry("attribute").unwrap().entries.clone();
    let dig_blocks: Vec<std::ops::Range<u32>> = DIGS
        .iter()
        .map(|(name, ..)| {
            let b = tables.block(name).unwrap();
            b.first_state..b.first_state + b.state_count()
        })
        .collect();
    let mut me: Option<[i64; 3]> = None;
    let registry_data_id = tables.packet_id(
        Phase::Configuration,
        Direction::Clientbound,
        "registry_data",
    );
    let disguised_id = cb("disguised_chat");
    // The client's `chat_type` registry as it got it.
    let mut chat_types: Vec<String> = Vec::new();
    let section_update_id = cb("section_blocks_update");
    // Block changes (position, state) of the last frame.
    let mut updates: Vec<(i64, u32)> = Vec::new();
    let mut entity_id = None;
    let wall = tables.block("cobblestone_wall").unwrap();
    let walls = wall.first_state..wall.first_state + wall.state_count();
    let block_entity_types = tables
        .registry("block_entity_type")
        .unwrap()
        .entries
        .clone();
    let player_type = tables
        .registry("entity_type")
        .and_then(|r| {
            r.entries
                .iter()
                .position(|e| e.trim_start_matches("minecraft:") == "player")
        })
        .unwrap() as i32;
    let arrow_type = tables
        .registry("entity_type")
        .and_then(|r| {
            r.entries
                .iter()
                .position(|e| e.trim_start_matches("minecraft:") == "arrow")
        })
        .unwrap() as i32;
    let arrow_packets: Vec<(i32, &str)> = [
        "add_entity",
        "set_entity_motion",
        "set_entity_data",
        "remove_entities",
    ]
    .into_iter()
    .filter_map(|n| Some((cb(n)?, n)))
    .collect();
    let chat_ids: Vec<i32> = ["system_chat", "player_chat", "disguised_chat"]
        .iter()
        .filter_map(|n| cb(n))
        .collect();
    let name = player(protocol);
    let token = format!("hello-{name}");
    let mut c = match Client::connect(addr, module.clone()).await {
        Ok(c) => c,
        Err(e) => {
            o.error = Some(format!("connect: {e}"));
            return o;
        }
    };
    let r: Result<(), pumbo_testclient::ClientError> = async {
        c.send(&Intention {
            protocol,
            address: "127.0.0.1".into(),
            port: addr.port(),
            intent: Intention::LOGIN,
        })
        .await?;
        c.phase = Phase::Login;
        c.send(&LoginStart {
            name: name.clone(),
            uuid: pumbo_identity::offline_uuid(&name),
        })
        .await?;
        let mut play_since = None;
        let mut last_login = Instant::now();
        let mut switch_sent = 0;
        let mut chat_sent = false;
        let mut command_at = None;
        let deadline = Instant::now() + idle() + Duration::from_secs(60);
        while Instant::now() < deadline {
            let (kind, f) = match c.recv_within(Duration::from_secs(1)).await {
                Ok(x) => x,
                Err(pumbo_testclient::ClientError::Timeout) => (
                    None,
                    pumbo_protocol::RawFrame {
                        id: -1,
                        payload: Default::default(),
                    },
                ),
                Err(e) => return Err(e),
            };
            // A 26.3 client stores the stacks and block entities it got (`PUMBO_MV_SLOTS`, fixtures for
            // `pumbo-translate`).
            if protocol == 777
                && c.phase == Phase::Play
                && let Some(path) = std::env::var_os("PUMBO_MV_SLOTS")
                && let Some(n) = [
                    "container_set_slot",
                    "set_player_inventory",
                    "container_set_content",
                    "block_entity_data",
                ]
                .into_iter()
                .find(|n| cb(n) == Some(f.id))
            {
                let hex: String = f.payload.iter().map(|b| format!("{b:02x}")).collect();
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .unwrap();
                let _ = writeln!(file, "{n} {hex}");
            }
            if f.id >= 0 {
                o.frames += 1;
                o.bytes += f.payload.len();
                if c.phase == Phase::Play {
                    let n = tables
                        .packets
                        .iter()
                        .find(|p| {
                            p.phase == Phase::Play
                                && p.direction == Direction::Clientbound
                                && p.id == f.id
                        })
                        .map_or_else(|| f.id.to_string(), |p| p.name.clone());
                    *o.kinds.entry(n).or_default() += 1;
                }
            }
            if c.phase == Phase::Play
                && let Some((_, name)) = arrow_packets.iter().find(|(id, _)| *id == f.id)
                && let Err(e) = track_arrow(&mut o.arrows, protocol, arrow_type, name, &f.payload)
            {
                o.error = Some(format!("{name}: {e}"));
            }
            match (c.phase, kind) {
                (Phase::Login, Some(PacketKind::LoginCompression)) => {
                    let p: LoginCompression = c.decode(&f)?;
                    c.set_compression(p.threshold);
                }
                (Phase::Login, Some(PacketKind::LoginFinished)) => {
                    c.send(&LoginAcknowledged).await?;
                    c.phase = Phase::Configuration;
                    c.send(&ClientInformation {
                        locale: "en_us".into(),
                        view_distance: 3,
                        chat_mode: 0,
                        chat_colors: true,
                        skin_parts: 0x7F,
                        main_hand: 1,
                        text_filtering: false,
                        server_listing: true,
                        particle_status: 0,
                    })
                    .await?;
                    let mut brand = Vec::new();
                    let _ = brand.put_string("vanilla", 32767);
                    c.send(&ServerboundCustomPayload {
                        channel: "minecraft:brand".into(),
                        data: brand,
                    })
                    .await?;
                }
                (Phase::Login, Some(PacketKind::LoginDisconnect)) => {
                    o.error = Some(format!(
                        "login refused: {}",
                        String::from_utf8_lossy(&f.payload)
                    ));
                    return Ok(());
                }
                (Phase::Configuration, Some(PacketKind::SelectKnownPacks)) => {
                    let p: SelectKnownPacks = c.decode(&f)?;
                    c.send(&p).await?;
                }
                (Phase::Configuration, Some(PacketKind::CodeOfConduct)) => {
                    c.send(&AcceptCodeOfConduct).await?
                }
                (_, Some(PacketKind::ResourcePackPush)) => {
                    let p: ResourcePackPush = c.decode(&f)?;
                    c.send(&ResourcePackResponse {
                        id: p.id,
                        result: ResourcePackResponse::DECLINED,
                    })
                    .await?;
                }
                (Phase::Configuration, Some(PacketKind::FinishConfiguration)) => {
                    c.send(&FinishConfiguration).await?;
                    c.phase = Phase::Play;
                    play_since.get_or_insert_with(Instant::now);
                }
                (_, Some(PacketKind::KeepAlive)) => {
                    let k: KeepAlive = c.decode(&f)?;
                    c.send(&k).await?;
                    if c.phase == Phase::Play {
                        o.keep_alives += 1;
                    }
                }
                (_, Some(PacketKind::Ping)) => {
                    let p: Ping = c.decode(&f)?;
                    c.send(&Pong { id: p.id }).await?;
                }
                (_, Some(PacketKind::Disconnect)) => {
                    o.kick = Some(
                        String::from_utf8_lossy(&f.payload)
                            .chars()
                            .filter(|c| !c.is_control())
                            .collect(),
                    );
                    return Ok(());
                }
                (Phase::Play, Some(PacketKind::StartConfiguration)) => {
                    // The proxy moves the client to the next server.
                    c.send(&pumbo_protocol::packets::play::ConfigurationAcknowledged)
                        .await?;
                    c.phase = Phase::Configuration;
                }
                (Phase::Play, Some(PacketKind::Login)) => {
                    entity_id = f
                        .payload
                        .get(..4)
                        .map(|b| i32::from_be_bytes(b.try_into().unwrap()));
                    o.chunks_per_login.push(0);
                    last_login = Instant::now();
                    if !o.joined {
                        o.joined = true;
                        let _ = joined.send(protocol).await;
                    }
                }
                (Phase::Play, _) if Some(f.id) == batch_id => {
                    // Like a client: ask for the next batch (Pumpkin waits for it).
                    let mut p = Vec::new();
                    p.extend_from_slice(&20.0f32.to_be_bytes());
                    c.send_raw(id("chunk_batch_received"), &p).await?;
                }
                (Phase::Play, _) if Some(f.id) == info_id => {
                    match c.decode::<pumbo_protocol::packets::world::PlayerInfoUpdate>(&f) {
                        Ok(p) if p.actions & 1 != 0 => {
                            o.infos.extend(p.entries.iter().map(|e| e.id));
                        }
                        Ok(_) => {}
                        Err(e) => o.bad_infos.push(e.to_string()),
                    }
                }
                (Phase::Play, _) if Some(f.id) == info_remove_id => {
                    let mut r = &f.payload[..];
                    for _ in 0..var_int(&mut r).unwrap_or(0) {
                        if let Ok(id) = take(&mut r, 16) {
                            o.infos.remove(&uuid::Uuid::from_slice(id).unwrap());
                        }
                    }
                }
                (Phase::Play, _) if Some(f.id) == add_entity_id => {
                    let mut r = &f.payload[..];
                    let _ = var_int(&mut r);
                    let id = uuid::Uuid::from_slice(take(&mut r, 16).unwrap()).unwrap();
                    if var_int(&mut r) == Ok(player_type) {
                        if o.infos.contains(&id) {
                            o.players_seen.insert(id);
                        } else {
                            o.players_without_info.push(id);
                        }
                    }
                }
                (Phase::Play, _) if Some(f.id) == chunk_id => {
                    match check_chunk(protocol, &f.payload, states, biomes) {
                        Ok(()) => {
                            o.chunks += 1;
                            if let Some(n) = o.chunks_per_login.last_mut() {
                                *n += 1;
                            }
                        }
                        Err(e) => o.bad_chunks.push(e),
                    }
                }
                (Phase::Play, _) if Some(f.id) == block_update_id => {
                    let pos = i64::from_be_bytes(f.payload[..8].try_into().unwrap());
                    let mut r = &f.payload[8..];
                    updates.push((pos, var_int(&mut r).unwrap_or(-1) as u32));
                }
                (Phase::Play, _) if Some(f.id) == section_update_id => {
                    // Vanilla sends blocks changed in one tick per section.
                    let section = i64::from_be_bytes(f.payload[..8].try_into().unwrap());
                    let (sx, sy, sz) = (section >> 42, section << 44 >> 44, section << 22 >> 42);
                    let mut r = &f.payload[8..];
                    for _ in 0..var_int(&mut r).unwrap_or(0) {
                        let mut v = 0_i64;
                        for shift in (0..70).step_by(7) {
                            let b = take(&mut r, 1).unwrap()[0];
                            v |= i64::from(b & 0x7F) << shift;
                            if b & 0x80 == 0 {
                                break;
                            }
                        }
                        let at = [
                            sx * 16 + (v >> 8 & 15),
                            sy * 16 + (v & 15),
                            sz * 16 + (v >> 4 & 15),
                        ];
                        updates.push((block_pos(at), (v >> 12) as u32));
                    }
                }
                (Phase::Play, _) if Some(f.id) == ack_id => {
                    let mut r = &f.payload[..];
                    o.dig_acked = o.dig_acked.max(var_int(&mut r).unwrap_or(0));
                }
                (Phase::Play, _) if Some(f.id) == attributes_id => {
                    let mut r = &f.payload[..];
                    if var_int(&mut r).ok() == entity_id {
                        for _ in 0..var_int(&mut r).unwrap_or(0) {
                            let name = usize::try_from(var_int(&mut r).unwrap_or(-1))
                                .ok()
                                .and_then(|i| attribute_names.get(i))
                                .map_or("?".to_string(), |n| {
                                    n.trim_start_matches("minecraft:").to_string()
                                });
                            let base =
                                f64::from_be_bytes(take(&mut r, 8).unwrap().try_into().unwrap());
                            o.attributes.insert(name, base);
                            for _ in 0..var_int(&mut r).unwrap_or(0) {
                                let len = var_int(&mut r).unwrap_or(0) as usize;
                                let _ = take(&mut r, len + 9);
                            }
                        }
                    }
                }
                (Phase::Play, _) if Some(f.id) == block_entity_id => {
                    let mut r = &f.payload[8..];
                    let kind = var_int(&mut r).unwrap_or(-1);
                    let name = usize::try_from(kind)
                        .ok()
                        .and_then(|k| block_entity_types.get(k))
                        .map_or("?", |n| n.trim_start_matches("minecraft:"))
                        .to_string();
                    match pumbo_nbt::read_network(&mut r, pumbo_nbt::Limits::BACKEND) {
                        Ok(tag) => {
                            // Sherds: a list of items before 26.3, by side since.
                            let sherds = tag.as_ref().and_then(|t| t.as_compound()?.get("sherds"));
                            let pot_ok = match sherds {
                                Some(pumbo_nbt::Tag::List(_)) => protocol < 777,
                                Some(pumbo_nbt::Tag::Compound(_)) => protocol >= 777,
                                _ => true,
                            };
                            if !pot_ok {
                                o.bad_block_entities.push(format!("{name}: {tag:?}"));
                            }
                        }
                        Err(e) => o.bad_block_entities.push(format!("{name}: {e}")),
                    }
                    *o.block_entities.entry(name).or_default() += 1;
                }
                (Phase::Play, _) if Some(f.id) == position_id => {
                    // Teleport ID: first field since 1.21.2, last before.
                    let mut r = &f.payload[..];
                    let tp = if protocol >= 768 {
                        var_int(&mut r).unwrap_or(0)
                    } else {
                        let mut tail = &f.payload[33..];
                        var_int(&mut tail).unwrap_or(0)
                    };
                    let pos: Vec<i64> = r
                        .chunks(8)
                        .take(3)
                        .map(|b| f64::from_be_bytes(b.try_into().unwrap_or([0; 8])).floor() as i64)
                        .collect();
                    if let (Ok(mut spawn), [x, y, z], None) = (SPAWN.lock(), pos.as_slice(), me) {
                        me = Some([*x, *y, *z]);
                        spawn.push((addr.port(), protocol, [*x, *y, *z]));
                    }
                    let mut p = Vec::new();
                    p.put_varint(tp);
                    if protocol >= 777 {
                        // 26.3 confirms with the position (24 bytes) and rotation (8 bytes after
                        // the 24-byte velocity).
                        p.extend_from_slice(&r[..24]);
                        p.extend_from_slice(&r[48..56]);
                    }
                    c.send_raw(id("accept_teleportation"), &p).await?;
                    // Like a client: loaded (1.21.4+; the translator sends it for older clients),
                    // then the position, on the ground. Pumpkin 0.2.1 spawns the players already
                    // there only after the joining player's first move, and ignores moves before
                    // `player_loaded`.
                    if let Some(loaded) =
                        tables.packet_id(Phase::Play, Direction::Serverbound, "player_loaded")
                    {
                        c.send_raw(loaded, &[]).await?;
                    }
                    let mut p = r[..24].to_vec();
                    p.push(1);
                    c.send_raw(id("move_player_pos"), &p).await?;
                }
                (Phase::Configuration, _) if Some(f.id) == registry_data_id => {
                    let mut r = &f.payload[..];
                    let len = var_int(&mut r).unwrap() as usize;
                    if take(&mut r, len).unwrap() == b"minecraft:chat_type" {
                        chat_types.clear();
                        for _ in 0..var_int(&mut r).unwrap() {
                            let len = var_int(&mut r).unwrap() as usize;
                            chat_types
                                .push(String::from_utf8_lossy(take(&mut r, len).unwrap()).into());
                            if take(&mut r, 1).unwrap()[0] != 0 {
                                pumbo_nbt::read_network(&mut r, pumbo_nbt::Limits::BACKEND)
                                    .unwrap();
                            }
                        }
                    }
                }
                (Phase::Play, _) if chat_ids.contains(&f.id) => {
                    if Some(f.id) == disguised_id && contains(&f.payload, "hello-") {
                        let mut r = &f.payload[..];
                        if pumbo_nbt::read_network(&mut r, pumbo_nbt::Limits::BACKEND).is_ok() {
                            let holder = var_int(&mut r).unwrap_or(0);
                            o.disguised_chat_types.insert(
                                usize::try_from(holder - 1)
                                    .ok()
                                    .and_then(|i| chat_types.get(i).cloned())
                                    .unwrap_or_else(|| format!("holder {holder}")),
                            );
                        }
                    }
                    if contains(&f.payload, "pumbo-link") {
                        // `clickEvent` before 1.21.5, `click_event` since.
                        let old = contains(&f.payload, "clickEvent");
                        let new = contains(&f.payload, "click_event");
                        o.link = Some(if protocol < 770 {
                            old && !new
                        } else {
                            new && !old
                        });
                    }
                    if contains(&f.payload, &token) {
                        o.chat = true;
                    }
                    if command_at.is_some() && contains(&f.payload, "commands.list") {
                        o.command = true;
                    }
                }
                _ => {}
            }
            for (pos, state) in updates.drain(..) {
                if walls.contains(&state) {
                    o.walls += 1;
                }
                if let Some(at) = me
                    && let Some(k) =
                        (0..DIGS.len()).find(|k| block_pos(dig_cell(protocol, *k, at)) == pos)
                {
                    o.dig_states[k] = Some(state);
                }
            }
            if let Some(at) = me {
                let placed = o
                    .dig_states
                    .iter()
                    .zip(&dig_blocks)
                    .all(|(s, b)| s.is_some_and(|s| b.contains(&s)));
                if placed && o.dig_sequence == 0 {
                    // Like a client: on the ground, the tool in hand, start, the mining time,
                    // finish (2 before 26.3, which inserted an action at 1).
                    let tick_end =
                        tables.packet_id(Phase::Play, Direction::Serverbound, "client_tick_end");
                    for (k, (_, slot, ticks)) in DIGS.iter().enumerate() {
                        c.send_raw(id("set_carried_item"), &slot.to_be_bytes())
                            .await?;
                        c.send_raw(id("move_player_status_only"), &[1]).await?;
                        if let Some(t) = tick_end {
                            c.send_raw(t, &[]).await?;
                        }
                        for action in [0, if protocol >= 777 { 3 } else { 2 }] {
                            if action != 0 {
                                tokio::time::sleep(Duration::from_millis(50 * ticks)).await;
                            }
                            o.dig_sequence += 1;
                            let mut p = Vec::new();
                            p.put_varint(action);
                            p.extend_from_slice(
                                &block_pos(dig_cell(protocol, k, at)).to_be_bytes(),
                            );
                            p.push(1); // face: up
                            p.put_varint(o.dig_sequence);
                            c.send_raw(id("player_action"), &p).await?;
                        }
                    }
                    // A bow shot (bow in hotbar slot 2, arrows in 3), upwards: draw for 8 ticks
                    // (lands within the view distance), release (5 before 26.3, which inserted an
                    // action at 1).
                    c.send_raw(id("set_carried_item"), &2i16.to_be_bytes())
                        .await?;
                    let mut p = Vec::new();
                    p.put_varint(0); // main hand
                    p.put_varint(o.dig_sequence + 1);
                    // A different direction per client.
                    p.extend_from_slice(&(protocol as f32 * 36.0).to_be_bytes());
                    p.extend_from_slice(&(-30.0f32).to_be_bytes());
                    c.send_raw(id("use_item"), &p).await?;
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    let mut p = Vec::new();
                    p.put_varint(if protocol >= 777 { 6 } else { 5 });
                    p.extend_from_slice(&0i64.to_be_bytes());
                    p.push(0);
                    p.put_varint(0);
                    c.send_raw(id("player_action"), &p).await?;
                    o.shot = true;
                }
            }
            if let Some(since) = play_since {
                if !chat_sent && since.elapsed() > Duration::from_secs(3) {
                    chat_sent = true;
                    c.send(&Chat {
                        message: token.clone(),
                        timestamp: 0,
                        salt: 0,
                        signature: None,
                        last_seen: LastSeen {
                            offset: 0,
                            acknowledged: [0; 3],
                            checksum: 0,
                        },
                    })
                    .await?;
                }
                if command_at.is_none() && since.elapsed() > Duration::from_secs(5) {
                    command_at = Some(Instant::now());
                    c.send(&ChatCommand {
                        command: "list".into(),
                    })
                    .await?;
                }
                if c.phase == Phase::Play
                    && switch_sent < visits.len()
                    && switch_sent + 1 == o.chunks_per_login.len()
                    && last_login.elapsed() > Duration::from_secs(8)
                {
                    c.send(&ChatCommand {
                        command: format!("server {}", visits[switch_sent]),
                    })
                    .await?;
                    switch_sent += 1;
                }
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = r {
        o.error = Some(e.to_string());
    }
    // A 26.3 session (no translation) is kept for the translator benchmark.
    if protocol == 777
        && let Some(path) = std::env::var_os("PUMBO_MV_RECORD")
    {
        let frames = c.close().await;
        std::fs::write(path, pumbo_testclient::recording::encode(&frames)).unwrap();
    }
    o
}
