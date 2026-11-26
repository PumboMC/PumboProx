//! Two vanilla servers of every protocol: switches, reconnects, packs and fallback.

use super::*;

fn set_pack(dir: &Path, url: &str, sha1: &str) {
    let path = dir.join("server.properties");
    let props = std::fs::read_to_string(&path).unwrap();
    let props: String = props
        .lines()
        .map(|l| {
            if l.starts_with("resource-pack=") {
                format!("resource-pack={url}\n")
            } else if l.starts_with("resource-pack-sha1=") {
                format!("resource-pack-sha1={sha1}\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    std::fs::write(path, props).unwrap();
}

fn start_vanilla(dir: &Path, jar: &Path, port: u16) -> Result<Server, String> {
    let mut s = Server::start(dir, jar, "java").map_err(|e| e.to_string())?;
    eprintln!("vanilla pid {} on {port}", s.pid);
    s.wait_ready(
        SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(240),
    )
    .map_err(|e| e.to_string())?;
    Ok(s)
}

fn vanilla_switch_one(protocol: i32) -> Result<SwitchRow, String> {
    let tables = pumbo_data::tables(ProtocolVersion(protocol)).map_err(|e| e.to_string())?;
    let release = tables.releases.last().ok_or("no release")?.name.clone();
    let home = std::env::var("HOME").unwrap_or_default();
    let jar = env_path("PUMBO_JARS", &format!("{home}/.cache/pumbo-datagen"))
        .join(&release)
        .join("server.jar");
    let d1 = work().join("vanilla").join(format!("{release}-b1"));
    let d2 = work().join("vanilla").join(format!("{release}-b2"));
    prepare_dir(&d1, B1_PORT, protocol).map_err(|e| e.to_string())?;
    prepare_dir(&d2, B2_PORT, protocol).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let (r1, r2) = std::thread::scope(|s| {
        let a = s.spawn(|| start_vanilla(&d1, &jar, B1_PORT));
        let b = s.spawn(|| start_vanilla(&d2, &jar, B2_PORT));
        (a.join().unwrap(), b.join().unwrap())
    });
    let (b1, mut b2) = match (r1, r2) {
        (Ok(a), Ok(b)) => (Some(a), Some(b)),
        (a, b) => {
            for s in [a, b].into_iter().flatten() {
                s.stop();
            }
            return Err("a vanilla server did not start".into());
        }
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let round_trips = env_num("PUMBO_ROUND_TRIPS", 50);
    let reconnects = env_num("PUMBO_RECONNECTS", 20);
    // Boxed: the future is large in debug builds and the test thread's stack small.
    let result = rt.block_on(Box::pin(async {
        let op = pumbo_identity::offline_uuid(PLAYER);
        let cfg = format!(
            "listener:\n  - bind: \"127.0.0.1:{PROXY_PORT}\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
             servers:\n  b1: {{ address: \"127.0.0.1:{B1_PORT}\", protocol: {protocol} }}\n\
             \x20 b2: {{ address: \"127.0.0.1:{B2_PORT}\", protocol: {protocol} }}\n\
             routing:\n  try: [b1, b2]\nswitching:\n  reconnect-cooldown-ms: 0\n\
             commands:\n  operators: [{op}]\n"
        );
        let (proxy, addr) = start_proxy(&cfg).await;
        let r = async {
            let mut p = Player::join(addr, module(protocol), JoinOptions::new(PLAYER))
                .await
                .map_err(|e| format!("join: {e}"))?;
            // The vanilla tree with the proxy's commands, read back.
            p.pump(WAIT, |p| p.commands.is_some()).await.map_err(|e| e.to_string())?;
            let t = p.commands.clone().ok_or("no command tree")?;
            let roots: Vec<String> = t.nodes[t.root as usize]
                .children
                .iter()
                .map(|c| &t.nodes[*c as usize])
                .filter(|n| n.kind() == NODE_LITERAL)
                .filter_map(|n| n.name.clone())
                .collect();
            let merged: Vec<String> = ["server", "glist", "send", "find", "alert"]
                .iter()
                .filter(|n| roots.iter().any(|r| r == *n))
                .map(|n| n.to_string())
                .collect();
            if !roots.iter().any(|r| r == "gamemode") || merged.len() != 5 {
                return Err(format!("tree not merged: {roots:?}"));
            }
            let mut switches = 0;
            for i in 0..round_trips {
                for to in ["b2", "b1"] {
                    p.command(&format!("server {to}")).await.map_err(|e| e.to_string())?;
                    next_login(&mut p, &format!("round trip {i} to {to}")).await?;
                    switches += 1;
                }
            }
            let id = pumbo_identity::offline_uuid(PLAYER);
            for i in 0..reconnects {
                if !proxy.reconnect(id) {
                    return Err("reconnect not queued".into());
                }
                next_login(&mut p, &format!("reconnect {i}")).await?;
            }
            if p.packs_pushed.len() != 1 {
                return Err(format!("same pack sent {} times", p.packs_pushed.len()));
            }
            // B2 shuts down: the player lands on B1.
            p.command("server b2").await.map_err(|e| e.to_string())?;
            next_login(&mut p, "to b2 before stop").await?;
            let first_pack = p.packs_pushed[0];
            let s2 = b2.take().ok_or("b2")?;
            let stopper = std::thread::spawn(move || s2.stop());
            next_login(&mut p, "fallback after b2 stop").await?;
            stopper.join().map_err(|_| "stop thread")?;
            if !p.pump(WAIT, |p| p.messages.iter().any(|m| m.contains("You were moved to b1"))).await.map_err(|e| e.to_string())? {
                return Err(format!("no fallback notice: {:?}", p.messages));
            }
            // B2 again, with another pack.
            set_pack(&d2, "https\\://example.invalid/other.zip", "fedcba9876543210fedcba9876543210fedcba98");
            let d2c = d2.clone();
            let jarc = jar.clone();
            b2 = Some(tokio::task::spawn_blocking(move || start_vanilla(&d2c, &jarc, B2_PORT)).await.map_err(|e| e.to_string())??);
            p.command("server b2").await.map_err(|e| e.to_string())?;
            next_login(&mut p, "to the restarted b2").await?;
            if p.packs_pushed.len() != 2 || !p.packs_popped.contains(&Some(first_pack)) {
                return Err(format!("packs: pushed {:?}, popped {:?}", p.packs_pushed, p.packs_popped));
            }
            // B1 is killed while the player is on it: fallback to B2.
            p.command("server b1").await.map_err(|e| e.to_string())?;
            next_login(&mut p, "back to b1").await?;
            kill(b1.as_ref().ok_or("b1")?.pid);
            next_login(&mut p, "fallback after b1 kill").await?;
            let on = proxy.find_player(PLAYER).and_then(|e| e.server);
            if on.as_deref() != Some("b2") || p.disconnect.is_some() {
                return Err(format!("ended on {on:?}, {:?}", p.disconnect));
            }
            let (pushes, pops) = (p.packs_pushed.len(), p.packs_popped.len());
            p.close().await;
            // E3's play script on the remaining server (B1 is dead, so the
            // join falls through the try list): titles, boss bars, teams,
            // dialogs, chat and the final kick through the E4 relay.
            let out = Box::pin(pumbo_testclient::run(
                addr,
                module(protocol),
                &SessionOptions { name: PLAYER.into(), ..SessionOptions::default() },
            ))
            .await
            .map_err(|e| e.to_string())?;
            if out.ending != Ending::Disconnected(FINAL_KICK.into()) {
                return Err(format!("play script: {:?} {:?}", out.ending, out.notes));
            }
            let row = SwitchRow {
                protocol,
                release: release.clone(),
                switches,
                reconnects,
                merged,
                tree_nodes: t.nodes.len(),
                pushes,
                pops,
                seconds: started.elapsed().as_secs(),
            };
            Ok(row)
        }
        .await;
        proxy.stop();
        r
    }));
    for s in [b1, b2].into_iter().flatten() {
        s.stop();
    }
    result
}

#[test]
#[ignore = "starts two vanilla servers of every protocol"]
fn vanilla_switching() {
    let only: Vec<i32> = std::env::var("PUMBO_ONLY")
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    let mut failed = Vec::new();
    for p in pumbo_data::protocols().map(|p| p.0) {
        if !only.is_empty() && !only.contains(&p) {
            continue;
        }
        // Debug builds of the client futures need more than the 2 MiB of a test thread.
        let run = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || vanilla_switch_one(p))
            .unwrap()
            .join()
            .unwrap();
        match run {
            Ok(r) => eprintln!(
                "OK   {} ({}): {} switches, {} reconnects, tree {} nodes with {:?}, packs pushed {} popped {}, {} s",
                r.protocol,
                r.release,
                r.switches,
                r.reconnects,
                r.tree_nodes,
                r.merged,
                r.pushes,
                r.pops,
                r.seconds
            ),
            Err(e) => {
                eprintln!("FAIL {p}: {e}");
                failed.push(p);
            }
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}
