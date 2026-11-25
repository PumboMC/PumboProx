//! The scripted backend's loop: what it answers and records for each packet.

use super::*;

pub(super) async fn serve(
    stream: TcpStream,
    spec: &Spec,
    log: &Arc<Mutex<Log>>,
    online_id: &mut Option<Uuid>,
) -> Result<(), String> {
    let e = |e: pumbo_prox::conn::ConnError| e.to_string();
    let mut c = Conn::new(
        Box::pin(stream),
        FrameConfig::from_client(),
        FrameConfig::from_backend(),
    );
    let (f, _) = c.read_frame().await.map_err(e)?;
    let hs: Intention = decode(&*module(PROTOCOL), &f.payload);
    let m = module(hs.protocol);
    let m = &*m;
    let (f, _) = c.read_frame().await.map_err(e)?;
    let start: LoginStart = decode(m, &f.payload);
    // Like vanilla, a login waits for an old connection of the same player
    // to go; one still there after a second is a duplicate.
    let mut duplicate = true;
    for _ in 0..20 {
        if log.lock().unwrap().online.insert(start.uuid) {
            duplicate = false;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if duplicate {
        log.lock().unwrap().duplicates += 1;
    }
    *online_id = Some(start.uuid);
    if let Some(key) = spec.login_cookie {
        send(&mut c, m, Phase::Login, &CookieRequest { key: key.into() });
        c.flush().await.map_err(e)?;
        let (f, _) = c.read_frame().await.map_err(e)?;
        record(m, Phase::Login, f.id, &f.payload, log);
    }
    if let Some(t) = spec.compression {
        send(&mut c, m, Phase::Login, &LoginCompression { threshold: t });
        c.flush().await.map_err(e)?;
        c.set_compression(t);
    }
    send(
        &mut c,
        m,
        Phase::Login,
        &LoginFinished {
            profile: pumbo_protocol::packets::common::GameProfile {
                id: start.uuid,
                name: start.name,
                properties: Vec::new(),
            },
            strict_error_handling: true,
            session_id: Some(Uuid::nil()),
        },
    );
    c.flush().await.map_err(e)?;
    let (f, _) = c.read_frame().await.map_err(e)?;
    let _: LoginAcknowledged = decode(m, &f.payload);
    let cfg = Phase::Configuration;
    let mut brand = Vec::new();
    brand.put_string(spec.name, 64).unwrap();
    send(
        &mut c,
        m,
        cfg,
        &ClientboundCustomPayload {
            channel: "minecraft:brand".into(),
            data: brand,
        },
    );
    if let Some((id, hash)) = spec.pack {
        send(
            &mut c,
            m,
            cfg,
            &ResourcePackPush {
                id,
                url: format!("https://example.invalid/{hash}.zip"),
                hash: hash.into(),
                forced: false,
                prompt: None,
            },
        );
    }
    if spec.config_bulk > 0 {
        send(
            &mut c,
            m,
            cfg,
            &ClientboundCustomPayload {
                channel: "pumbo:bulk".into(),
                data: vec![7; spec.config_bulk],
            },
        );
    }
    c.flush().await.map_err(e)?;
    if let Some((host, port)) = spec.config_transfer.clone() {
        // Like vanilla: the server waits for the client to go.
        send(&mut c, m, cfg, &Transfer { host, port });
        c.flush().await.map_err(e)?;
        loop {
            c.fill().await.map_err(e)?;
        }
    }
    // Slow configuration: keep-alives that must be answered.
    let until = tokio::time::Instant::now() + spec.slow_config;
    let mut pending: Option<(i64, tokio::time::Instant)> = None;
    let mut next_id = 1000;
    let mut next_at = tokio::time::Instant::now();
    while tokio::time::Instant::now() < until {
        if pending.is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(1)) {
            log.lock().unwrap().missed_keep_alives += 1;
            send(
                &mut c,
                m,
                cfg,
                &Disconnect {
                    reason: text("Timed out"),
                },
            );
            c.flush().await.map_err(e)?;
            return Ok(());
        }
        if pending.is_none() && tokio::time::Instant::now() >= next_at {
            next_at += Duration::from_millis(300);
            next_id += 1;
            send(&mut c, m, cfg, &KeepAlive { id: next_id });
            c.flush().await.map_err(e)?;
            pending = Some((next_id, tokio::time::Instant::now()));
        }
        match tokio::time::timeout(Duration::from_millis(300), c.fill()).await {
            Ok(r) => {
                r.map_err(e)?;
            }
            Err(_) => continue,
        }
        while let Some((f, _)) = c.next_frame().map_err(|e| e.to_string())? {
            if m.packet_kind(cfg, Direction::Serverbound, f.id) == Some(PacketKind::KeepAlive) {
                let k: KeepAlive = decode(m, &f.payload);
                if pending.is_some_and(|(id, _)| id == k.id) {
                    pending = None;
                    log.lock().unwrap().config_keep_alives += 1;
                }
            } else {
                record(m, cfg, f.id, &f.payload, log);
            }
        }
    }
    send(&mut c, m, cfg, &FinishConfiguration);
    c.flush().await.map_err(e)?;
    loop {
        let (f, _) = c.read_frame().await.map_err(e)?;
        if !record(m, cfg, f.id, &f.payload, log) {
            break;
        }
    }
    let p = Phase::Play;
    if spec.sound_before_login {
        send(&mut c, m, p, &sound(EARLY_SOUND));
    }
    send(&mut c, m, p, &play_login());
    if let Some(names) = &spec.commands {
        send(&mut c, m, p, &tree(names));
    }
    if spec.play_extras {
        send(
            &mut c,
            m,
            p,
            &BossEvent {
                id: Uuid::from_u128(0xb055),
                action: BossAction::Add {
                    title: text("Boss"),
                    progress: 0.5,
                    color: 1,
                    overlay: 0,
                    flags: 0,
                },
            },
        );
        send(
            &mut c,
            m,
            p,
            &TabList {
                header: text("header"),
                footer: text("footer"),
            },
        );
        send(
            &mut c,
            m,
            p,
            &ShowDialog {
                dialog: DialogRef::Registry(0),
            },
        );
    }
    // Registered before the flush that carries the play login: a test can send a
    // command as soon as its client has joined, and the session must be there.
    let (tx, mut rx) = mpsc::unbounded_channel();
    {
        let mut l = log.lock().unwrap();
        l.joins += 1;
        l.ctl.push(tx);
    }
    c.flush().await.map_err(e)?;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut noise = tokio::time::interval(Duration::from_millis(10));
    let mut ka = 1;
    loop {
        tokio::select! {
            r = c.fill() => {
                r.map_err(e)?;
                while let Some((f, _)) = c.next_frame().map_err(|e| e.to_string())? {
                    record(m, p, f.id, &f.payload, log);
                }
            }
            _ = noise.tick(), if spec.noisy => {
                send(&mut c, m, p, &sound(NOISE));
                c.flush().await.map_err(e)?;
            }
            cmd = rx.recv() => match cmd {
                Some(Ctl::Kick(why)) => {
                    send(&mut c, m, p, &Disconnect { reason: text(why) });
                    c.flush().await.map_err(e)?;
                    return Ok(());
                }
                Some(Ctl::Close) | None => return Ok(()),
                Some(Ctl::Payload(channel, data)) => {
                    send(&mut c, m, p, &ClientboundCustomPayload { channel: channel.into(), data });
                    c.flush().await.map_err(e)?;
                }
                Some(Ctl::Bundle) => {
                    send(&mut c, m, p, &BundleDelimiter);
                    c.flush().await.map_err(e)?;
                }
                Some(Ctl::Transfer(host, port)) => {
                    send(&mut c, m, p, &Transfer { host, port });
                    c.flush().await.map_err(e)?;
                }
                Some(Ctl::StoreCookie(key, payload)) => {
                    // By hand: also over the 5120-byte limit.
                    let mut body = Vec::new();
                    body.put_string(key, 32767).unwrap();
                    body.put_varint(i32::try_from(payload.len()).unwrap());
                    body.extend_from_slice(&payload);
                    let id = m.packet_id(p, Direction::Clientbound, PacketKind::StoreCookie).unwrap();
                    c.queue(id, &body).unwrap();
                    c.flush().await.map_err(e)?;
                }
                Some(Ctl::CookieRequest(key)) => {
                    send(&mut c, m, p, &CookieRequest { key: key.into() });
                    c.flush().await.map_err(e)?;
                }
                Some(Ctl::Links) => {
                    let links = vec![ServerLink {
                        label: ServerLinkLabel::BuiltIn(0),
                        url: "https://example.invalid/".into(),
                    }];
                    send(&mut c, m, p, &ServerLinks { links });
                    let details = vec![("lobby".into(), "1".into())];
                    send(&mut c, m, p, &CustomReportDetails { details });
                    c.flush().await.map_err(e)?;
                }
            },
            _ = tick.tick() => {
                ka += 1;
                send(&mut c, m, p, &KeepAlive { id: ka });
                c.flush().await.map_err(e)?;
            }
        }
    }
}
