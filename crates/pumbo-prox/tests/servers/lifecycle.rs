//! A new server joins the network, stops with the proxy and takes the first players.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_new_server_joins_the_network() {
    let (proxy, addr, dir, lobby) = proxy("join", "Admin").await;
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    // Online before the server exists: its session must see it at once.
    let mut p = Player::join(addr, module(777), JoinOptions::new("Admin"))
        .await
        .unwrap();
    assert!(p.pump(WAIT, |p| !p.logins.is_empty()).await.unwrap());
    assert!(suggest(&mut p, 1, "/server ar").await.is_empty());
    new_server(&proxy, &dir, "arena", &lobby).await;
    let rt = proxy.runtime();
    let b = rt.backends.iter().find(|b| b.name == "arena").unwrap();
    let port = m.entry("arena").unwrap().port;
    assert_eq!(b.address, format!("127.0.0.1:{port}"));
    assert_eq!(b.protocol.map(|p| p.0), Some(777), "26.3");
    let version = m.entry("arena").unwrap().version;
    let engine = pumbo_core::engine::EngineRef {
        name: "pumpkin".into(),
        version: Some(version),
    };
    assert_eq!(b.engine, Some(engine));
    assert!(rt.config.servers.contains_key("lobby"));

    let started = console(&proxy, "prox servers start arena");
    assert!(started[0].contains("Starting arena"), "{started:?}");
    wait("ready", 20, || m.state("arena") == State::Ready).await;
    let list = console(&proxy, "prox servers").join("\n");
    assert!(
        list.contains("arena · ready · pumpkin 0.2.0+26.3-26.51"),
        "{list}"
    );

    // The player goes there with /server.
    assert_eq!(suggest(&mut p, 2, "/server ar").await, ["arena"]);
    p.command("server arena").await.unwrap();
    assert!(
        p.pump(WAIT, |p| p.logins.len() == 2).await.unwrap(),
        "{:?}",
        p.disconnect
    );
    let id = pumbo_identity::offline_uuid("Admin");
    wait("on arena", 5, || {
        proxy.server_of(id).as_deref() == Some("arena")
    })
    .await;
    p.command("prox servers logs arena 5").await.unwrap();
    assert!(common::message(&mut p, "last").await);
    p.command("server lobby").await.unwrap();
    assert!(p.pump(WAIT, |p| p.logins.len() == 3).await.unwrap());

    // A killed server comes back with a new process.
    let first = pid(&proxy, "arena").unwrap();
    let _ = Command::new("kill")
        .args(["-KILL", &first.to_string()])
        .status();
    wait("restarted", 20, || {
        m.state("arena") == State::Ready && pid(&proxy, "arena").is_some_and(|p| p != first)
    })
    .await;

    // Delete: off the list, the folder in the trash.
    let second = pid(&proxy, "arena").unwrap();
    console(&proxy, "prox servers delete arena");
    assert!(m.entry("arena").is_some(), "not without confirm");
    console(&proxy, "prox servers delete arena confirm");
    wait("deleted", 15, || {
        !proxy.runtime().backends.iter().any(|b| b.name == "arena")
    })
    .await;
    assert!(!alive(second));
    assert!(dir.join(".trash").read_dir().unwrap().count() == 1);
    assert!(suggest(&mut p, 3, "/server ar").await.is_empty());
    p.command("server arena").await.unwrap();
    assert!(common::message(&mut p, "There is no server named arena").await);
    p.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_stop_with_the_proxy_and_players_need_permission() {
    let (proxy, addr, dir, lobby) = proxy("stop", "Admin").await;
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    new_server(&proxy, &dir, "hub", &lobby).await;
    new_server(&proxy, &dir, "games", &lobby).await;
    console(&proxy, "prox servers start hub");
    console(&proxy, "prox servers start games");
    wait("ready", 20, || {
        m.state("hub") == State::Ready && m.state("games") == State::Ready
    })
    .await;
    let pids = [pid(&proxy, "hub").unwrap(), pid(&proxy, "games").unwrap()];

    // Not an operator: no server commands, no download from the game.
    let mut p = Player::join(addr, module(777), JoinOptions::new("Guest"))
        .await
        .unwrap();
    assert!(p.pump(WAIT, |p| !p.logins.is_empty()).await.unwrap());
    p.command("prox servers stop hub").await.unwrap();
    assert!(common::message(&mut p, "permission").await);
    assert_eq!(m.state("hub"), State::Ready);
    p.close().await;

    let start = Instant::now();
    m.shutdown().await;
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    for pid in pids {
        assert!(!alive(pid), "{pid}");
    }
    assert_eq!(m.state("hub"), State::Stopped);
    assert!(m.start("hub").is_err(), "no starts while stopping");
    let yml = std::fs::read_to_string(dir.join("servers.yml")).unwrap();
    assert!(!yml.contains("pid:"), "{yml}");
}

/// Download and play: no server yet, the first player waits in the Pumbox,
/// claims operator with the console's code, makes a server from the game,
/// and lands there once it is ready (it goes into `routing.try` by itself).
#[tokio::test(flavor = "multi_thread")]
async fn the_first_ready_server_takes_the_players_from_the_pumbox() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("prox-servers-pumbox-{}", std::process::id()));
    let version = dir.join("versions/pumpkin").join(TAG);
    std::fs::create_dir_all(&version).unwrap();
    std::fs::copy(fake_bin(), version.join("pumpkin")).unwrap();
    let (upstream, _) = backend().await;
    let config = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         limits:\n  connections-per-ip-per-second: 1000\n  concurrent-per-ip: 1000\n\
         managed-servers:\n  enabled: true\n  dir: \"{d}/servers\"\n  versions-dir: \"{d}/versions\"\n  \
         ports: {ports}\n  stop-timeout-secs: 5\n  \
         templates:\n    default: {{ autostart: false }}\n\
         # players join here\nrouting: {{}}\n",
        d = common::toml_path(&dir),
        ports = common::ephemeral_ports(),
    );
    let file = dir.join("pumboprox.yml");
    std::fs::write(&file, &config).unwrap();
    let (proxy, addr) = common::start_proxy_at(&config, Some(file.clone())).await;
    pumbo_prox::servers::start(&proxy).unwrap();
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    let code = commands::claim_code(&proxy).unwrap();

    let mut p = Player::join(addr, module(777), JoinOptions::new("Founder"))
        .await
        .unwrap();
    assert_eq!(p.logins[0].dimension, "pumbo:virtual");
    p.command("prox servers").await.unwrap();
    assert!(
        common::message(&mut p, "permission").await,
        "{:?}",
        p.messages
    );
    // An offline account claims nothing without the login gate; the console ops it.
    p.command(&format!("prox claim {code}")).await.unwrap();
    assert!(common::message(&mut p, "not premium").await);
    let rt = proxy.runtime();
    let done = commands::run(&proxy, &rt, &Source::Console, "prox op Founder").unwrap();
    assert!(done.lines[0].plain_text().contains("now an operator"));
    p.command(&format!("prox servers new arena {TAG}"))
        .await
        .unwrap();
    wait("created", 10, || {
        proxy.runtime().backends.iter().any(|b| b.name == "arena")
    })
    .await;
    let servers = dir.join("servers");
    std::fs::write(servers.join("arena/fake-upstream"), upstream.to_string()).unwrap();
    let toml = servers.join("arena/pumpkin.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(toml, format!("{text}\n[telemetry]\nenabled = false\n")).unwrap();
    p.command("prox servers start arena").await.unwrap();
    assert!(
        p.pump(Duration::from_secs(30), |p| p.logins.len() == 2)
            .await
            .unwrap(),
        "{:?} {:?}",
        p.disconnect,
        p.messages
    );
    assert_eq!(p.logins[1].dimension, "minecraft:overworld");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# players join here\nrouting:\n  try: [arena]\n"),
        "{text}"
    );
    p.close().await;
    m.shutdown().await;
}

/// `routing.try` may name a server the proxy has not made yet: a warning,
/// not a refusal to start.
#[tokio::test(flavor = "multi_thread")]
async fn routing_may_name_a_server_made_later() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("prox-servers-later-{}", std::process::id()));
    let config = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nforwarding:\n  mode: none\n\
         managed-servers:\n  enabled: true\n  dir: \"{d}/servers\"\n  versions-dir: \"{d}/versions\"\n  \
         ports: {ports}\nrouting:\n  try: [later]\nforced-hosts:\n  play.example.org: [later]\n",
        d = common::toml_path(&dir),
        ports = common::ephemeral_ports(),
    );
    let (proxy, _) = common::start_proxy(&config).await;
    pumbo_prox::servers::start(&proxy).unwrap();
    assert_eq!(proxy.runtime().config.try_order(), ["later"]);
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_from_the_game_are_off_by_default() {
    let (_proxy, addr, _, _) = proxy("dl", "Admin").await;
    let mut p = Player::join(addr, module(777), JoinOptions::new("Admin"))
        .await
        .unwrap();
    assert!(p.pump(WAIT, |p| !p.logins.is_empty()).await.unwrap());
    p.command("prox download pumpkin #1").await.unwrap();
    assert!(common::message(&mut p, "Downloads from the game are off").await);
    p.command("prox servers new bad_name").await.unwrap();
    assert!(common::message(&mut p, "invalid server name").await);
    p.close().await;
}
