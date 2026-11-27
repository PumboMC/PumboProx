//! Older clients on each backend, and older clients switching between servers.

use super::session::session;
use super::*;

fn run_backend(label: &str, protocols: &[i32]) -> Vec<Outcome> {
    // A fresh world per run: players saved dead or far away get no chunks.
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let work = env_path("PUMBO_MV_WORK", "target/pumbo-mv").join(run.to_string());
    let modern = |servers: &str| {
        let secret = secret_file("mv-pumpkin", SECRET);
        format!(
            "listener:\n  - bind: \"127.0.0.1:25651\"\nlogin:\n  online-mode: false\n{LIMITS}forwarding:\n  mode: modern\n  secret-file: \"{}\"\n\
             servers:\n{servers}routing:\n  try: [lobby]\n",
            toml_path(&secret)
        )
    };
    let wait = |port: u16| {
        wait_port(
            SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_secs(120),
        )
    };
    let mut visits = Vec::new();
    let (mut backends, proxy_cfg) = if label == "pumpkin" {
        let b = start_pumpkin(&work.join("pumpkin"), 25650);
        wait(25650);
        (
            vec![b],
            modern("  lobby: { address: \"127.0.0.1:25650\", protocol: 777 }\n"),
        )
    } else if label == "switch" {
        // Two Pumpkins; every client goes to the second and back with `/server`.
        let a = start_pumpkin(&work.join("pumpkin-a"), 25650);
        let b = start_pumpkin(&work.join("pumpkin-b"), 25652);
        wait(25650);
        wait(25652);
        visits = vec!["lobby2".to_string(), "lobby".to_string()];
        (
            vec![a, b],
            modern(
                "  lobby: { address: \"127.0.0.1:25650\", protocol: 777 }\n\
                 \x20 lobby2: { address: \"127.0.0.1:25652\", protocol: 777 }\n",
            ),
        )
    } else {
        (
            vec![start_vanilla(&work.join("vanilla"))],
            format!(
                "listener:\n  - bind: \"127.0.0.1:25653\"\nlogin:\n  online-mode: false\n{LIMITS}forwarding:\n  mode: none\n\
                 servers:\n  lobby: {{ address: \"127.0.0.1:25652\", protocol: 777 }}\nrouting:\n  try: [lobby]\n"
            ),
        )
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let outcomes = rt.block_on(async {
        let (proxy, addr) = start_proxy(&proxy_cfg).await;
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        // Clients join 2 s apart, so earlier ones see later ones join (player info, then spawn).
        let tasks: Vec<_> = protocols
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let (tx, visits) = (tx.clone(), visits.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2 * i as u64)).await;
                    session(addr, p, tx, visits).await
                })
            })
            .collect();
        drop(tx);
        // Everyone in, then the idle time, then a kick from the console.
        let mut joined = 0;
        let wait = tokio::time::Instant::now() + Duration::from_secs(60);
        while joined < protocols.len() {
            match tokio::time::timeout_at(wait, rx.recv()).await {
                Ok(Some(_)) => joined += 1,
                _ => break,
            }
        }
        eprintln!("{label}: {joined}/{} joined", protocols.len());
        tokio::time::sleep(idle()).await;
        // Blocks to dig next to every client, with the tools in hotbar slots 0 and 1 (`DIGS`).
        if label != "switch" {
            let spawns: Vec<(i32, [i64; 3])> = SPAWN
                .lock()
                .unwrap()
                .iter()
                .filter(|(port, ..)| *port == addr.port())
                .map(|(_, p, at)| (*p, *at))
                .collect();
            for b in &mut backends {
                // An arrow that hits another player is removed before it falls.
                if label == "vanilla" {
                    b.command("gamerule pvp false");
                }
                for &p in protocols {
                    b.command(&format!("gamemode survival {}", player(p)));
                    b.command(&format!("give {} iron_pickaxe", player(p)));
                    b.command(&format!("give {} iron_axe", player(p)));
                    b.command(&format!("give {} bow", player(p)));
                    b.command(&format!("give {} arrow 16", player(p)));
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            for b in &mut backends {
                for &(p, at) in &spawns {
                    for (k, (block, ..)) in DIGS.iter().enumerate() {
                        let [x, y, z] = dig_cell(p, k, at);
                        b.command(&format!("setblock {x} {y} {z} {block}"));
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        // Stacks with Pumpkin's components (tools, food, armor, heads, pots) must arrive.
        for b in &mut backends {
            for &p in protocols {
                for item in GIVES {
                    b.command(&format!("give {} {item}", player(p)));
                }
            }
        }
        // A link with a click event (its layout changed in 1.21.5).
        for b in &mut backends {
            b.command(
                r#"tellraw @a {"text":"pumbo-link","click_event":{"action":"open_url","url":"https://example.org"}}"#,
            );
        }
        // A bed, a pot, a sign and a wall next to the spawn (beds need a block entity before 26.2).
        let spawn = SPAWN.lock().ok().and_then(|s| {
            s.iter()
                .find(|(port, ..)| *port == addr.port())
                .map(|(.., p)| *p)
        });
        if let Some([x, y, z]) = spawn {
            for b in &mut backends {
                b.command(&format!("setblock {} {y} {z} red_bed", x + 2));
                b.command(&format!("setblock {} {y} {z} decorated_pot", x - 2));
                b.command(&format!("setblock {x} {y} {} oak_sign", z + 2));
                b.command(&format!("setblock {x} {y} {} cobblestone_wall", z - 2));
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        for b in &mut backends {
            for &p in protocols {
                b.command(&format!("kick {} {KICK}", player(p)));
            }
        }
        let mut out = Vec::new();
        for t in tasks {
            out.push(t.await.unwrap());
        }
        proxy.stop();
        out
    });
    for b in backends {
        b.stop();
    }
    outcomes
}

#[test]
#[ignore = "starts Pumpkin 0.2.0 and a vanilla 26.3 server"]
fn older_clients_on_26_3() {
    let only: Vec<i32> = std::env::var("PUMBO_ONLY")
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let mut protocols: Vec<i32> = (767..=776)
        .filter(|p| only.is_empty() || only.contains(p))
        .collect();
    // A 26.3 client (no translation) when recording or asked for in `PUMBO_ONLY`.
    if std::env::var_os("PUMBO_MV_RECORD").is_some() {
        protocols.push(777);
    } else if only.contains(&777) {
        // First in, so it sees the translated clients join.
        protocols.insert(0, 777);
    }
    let started = Instant::now();
    let backends = std::env::var("PUMBO_MV_BACKENDS").unwrap_or_else(|_| "pumpkin,vanilla".into());
    let handles: Vec<_> = ["pumpkin", "vanilla"]
        .into_iter()
        .filter(|b| backends.contains(b))
        .map(|label| {
            let protocols = protocols.clone();
            (
                label,
                std::thread::spawn(move || run_backend(label, &protocols)),
            )
        })
        .collect();
    let mut failed = Vec::new();
    let min_keep_alives = u32::try_from(idle().as_secs() / 15)
        .unwrap_or(0)
        .saturating_sub(1);
    for (label, h) in handles {
        let outcomes = h.join().unwrap();
        let reference = outcomes
            .iter()
            .find(|o| o.protocol == 777)
            .map(|o| &o.arrows);
        for o in &outcomes {
            let kicked = o.kick.as_deref().is_some_and(|k| k.contains(KICK));
            // All clients join at the spawn point, so each sees every other one. Pumpkin 0.2.0
            // spawns a joining player before its info; the translator holds the spawn, while a
            // 26.3 client (no translation) gets them in Pumpkin's order.
            let players_ok = (o.players_without_info.is_empty() || o.protocol == 777)
                && o.bad_infos.is_empty()
                && o.players_seen.len() + 1 >= protocols.len();
            let slots = ["container_set_slot", "set_player_inventory"]
                .iter()
                .filter_map(|n| o.kinds.get(*n))
                .sum::<usize>();
            let beds_ok =
                o.protocol >= 776 || o.block_entities.get("bed").copied().unwrap_or(0) > 0;
            // Every dug block ends as air, every action acknowledged.
            let dug = o.dig_sequence == 2 * DIGS.len() as i32
                && o.dig_acked >= o.dig_sequence
                && o.dig_states.iter().all(|s| *s == Some(0));
            // Pumpkin decorates player chat itself and sends it with its own `raw` chat type,
            // which the client must get (its `chat` would add an empty `<>`).
            let chat_type_ok =
                label != "pumpkin" || o.disguised_chat_types.iter().eq(["minecraft:raw"].iter());
            // Every arrow falls and ends in the ground or removed (no `in_ground` before 1.21.2),
            // with the velocities and the landing a 26.3 client got.
            let arrows_ok = o.shot
                && !o.arrows.is_empty()
                && o.arrows.iter().all(|(id, a)| {
                    let falls = a.vys.iter().any(|v| *v < a.vys[0] - 0.1);
                    let landed = a.in_ground || a.removed || o.protocol < 768;
                    let same = reference.and_then(|r| r.get(id)).is_none_or(|b| {
                        let mut tail = a.vys.iter().rev().zip(b.vys.iter().rev());
                        tail.all(|(x, y)| (x - y).abs() < 0.01)
                            && (a.in_ground == b.in_ground || o.protocol < 768)
                    });
                    falls && landed && same
                });
            let ok = o.joined
                && dug
                && arrows_ok
                && chat_type_ok
                && !o.attributes.is_empty()
                && o.link == Some(true)
                && o.walls > 0
                && slots >= GIVES.len()
                && beds_ok
                && o.bad_block_entities.is_empty()
                && o.chunks >= 9
                && o.bad_chunks.is_empty()
                && o.keep_alives >= min_keep_alives
                && o.chat
                && o.command
                && kicked
                && players_ok
                && o.error.is_none();
            eprintln!(
                "{} {label} {}: joined {}, chunks {} (bad {}), keep-alives {}, chat {}, command {}, kick {:?}, error {:?}, {} frames / {} KB",
                if ok { "OK  " } else { "FAIL" },
                o.protocol,
                o.joined,
                o.chunks,
                o.bad_chunks
                    .first()
                    .map_or("0".to_string(), |e| format!("{}: {e}", o.bad_chunks.len())),
                o.keep_alives,
                o.chat,
                o.command,
                o.kick,
                o.error,
                o.frames,
                o.bytes / 1024
            );
            eprintln!(
                "     slot updates {slots}, players seen {}, spawned before their info {:?}, bad player info {:?}",
                o.players_seen.len(),
                o.players_without_info,
                o.bad_infos.first()
            );
            eprintln!(
                "     link {:?}, walls {}, block entities {:?}, not in the client's layout {:?}",
                o.link,
                o.walls,
                o.block_entities,
                o.bad_block_entities.first()
            );
            eprintln!(
                "     dug {dug}: states {:?}, sequence {} acked {}, attributes {:?}",
                o.dig_states, o.dig_sequence, o.dig_acked, o.attributes
            );
            eprintln!("     disguised chat types {:?}", o.disguised_chat_types);
            for (id, a) in &o.arrows {
                let vys: Vec<String> = a.vys.iter().map(|v| format!("{v:.2}")).collect();
                eprintln!(
                    "     arrow {id}: in ground {}, removed {}, vy {}",
                    a.in_ground,
                    a.removed,
                    vys.join(" ")
                );
            }
            let mut top: Vec<_> = o.kinds.iter().collect();
            top.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
            eprintln!("     most frequent: {:?}", &top[..top.len().min(5)]);
            if !ok {
                failed.push(format!("{label} {}", o.protocol));
            }
        }
    }
    eprintln!("{} s", started.elapsed().as_secs());
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
#[ignore = "starts two Pumpkin 0.2.0 servers"]
fn older_clients_switch_servers() {
    let only: Vec<i32> = std::env::var("PUMBO_ONLY")
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let protocols: Vec<i32> = (767..=776)
        .filter(|p| only.is_empty() || only.contains(p))
        .collect();
    let mut failed = Vec::new();
    for o in run_backend("switch", &protocols) {
        let kicked = o.kick.as_deref().is_some_and(|k| k.contains(KICK));
        let ok = o.chunks_per_login.len() == 3
            && o.chunks_per_login.iter().all(|n| *n >= 9)
            && o.bad_chunks.is_empty()
            && kicked
            && o.error.is_none();
        eprintln!(
            "{} switch {}: chunks per server {:?} (bad {}), keep-alives {}, kick {:?}, error {:?}",
            if ok { "OK  " } else { "FAIL" },
            o.protocol,
            o.chunks_per_login,
            o.bad_chunks.len(),
            o.keep_alives,
            o.kick,
            o.error
        );
        if !ok {
            failed.push(o.protocol);
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}
