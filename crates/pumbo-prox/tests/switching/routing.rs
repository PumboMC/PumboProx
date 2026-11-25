//! Where a player lands: switches, fallback, forced hosts, transfers and offline servers.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn server_command_switches_back_and_forth() {
    let lobby = Backend::start(spec("lobby")).await;
    // Another compression threshold: frames are encoded again on the way.
    let games = Backend::start(Spec {
        compression: None,
        ..spec("games")
    })
    .await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Switcher").await;
    p.command("server").await.unwrap();
    assert!(
        message(&mut p, "You are on lobby").await,
        "{:?}",
        p.messages
    );
    for i in 0..10 {
        let to = if i % 2 == 0 { "games" } else { "lobby" };
        p.command(&format!("server {to}")).await.unwrap();
        next_login(&mut p).await;
        assert_eq!(
            proxy.find_player("switcher").unwrap().server.as_deref(),
            Some(to)
        );
    }
    assert_eq!(p.logins.len(), 11);
    assert_eq!(p.reconfigurations, 10);
    p.command("server lobby").await.unwrap();
    assert!(message(&mut p, "already connected to lobby").await);
    p.command("server nowhere").await.unwrap();
    assert!(message(&mut p, "no server named nowhere").await);
    // /glist needs an operator.
    p.command("glist").await.unwrap();
    assert!(
        until(&mut p, &lobby, |l| l
            .commands
            .contains(&"glist".to_string()))
        .await
    );
    // Every join got the client's settings and brand, nothing got /server.
    for b in [&lobby, &games] {
        b.with(|l| {
            assert_eq!(l.duplicates, 0);
            assert_eq!(l.client_information, l.joins, "{l:?}");
            assert!(l.brands.iter().all(|x| x == "vanilla") && l.brands.len() == l.joins);
            assert!(l.commands.iter().all(|c| !c.starts_with("server")));
        });
    }
    // The server brand gets the suffix.
    let brand = p
        .payloads
        .iter()
        .rev()
        .find(|(c, _)| c == "minecraft:brand")
        .unwrap();
    assert_eq!(
        Reader::new(&brand.1).string(64).unwrap(),
        "lobby (PumboProx)"
    );
    let metrics = proxy.metrics.render();
    assert!(
        metrics.contains("pumboprox_switches_total{result=\"ok\"} 10"),
        "{metrics}"
    );
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn fallback_after_shutdown_kick_or_lost_server_and_kick_otherwise() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Faller").await;
    p.command("server games").await.unwrap();
    next_login(&mut p).await;
    // A shutdown kick moves the player to the next server with a notice.
    games.ctl(Ctl::Kick("Server closed"));
    next_login(&mut p).await;
    assert!(
        message(&mut p, "You were moved to lobby: Server closed").await,
        "{:?}",
        p.messages
    );
    // A server that just goes away: the same.
    lobby.ctl(Ctl::Close);
    next_login(&mut p).await;
    assert!(
        message(&mut p, "You were moved to games").await,
        "{:?}",
        p.messages
    );
    assert_eq!(
        proxy.find_player("Faller").unwrap().server.as_deref(),
        Some("games")
    );
    // A plain kick disconnects with its reason.
    games.ctl(Ctl::Kick("You are banned"));
    p.pump(WAIT, |_| false).await.unwrap();
    assert_eq!(p.disconnect.as_deref(), Some("You are banned"));
    assert!(
        proxy
            .metrics
            .render()
            .contains("pumboprox_fallbacks_total 2")
    );
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_last_server_leaves_the_player_in_the_pumbox() {
    let lobby = Backend::start(spec("lobby")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby)], "")).await;
    let mut p = join(addr, "Alone").await;
    lobby.ctl(Ctl::Close);
    next_login(&mut p).await;
    assert_eq!(p.logins[1].dimension, "pumbo:virtual");
    assert!(
        message(&mut p, "Lost connection to the server.").await,
        "{:?}",
        p.messages
    );
    assert!(p.disconnect.is_none());
    // The server answers again: `/server` from the Pumbox goes there.
    p.command("server lobby").await.unwrap();
    next_login(&mut p).await;
    assert_eq!(p.logins[2].dimension, "minecraft:overworld");
    assert!(p.disconnect.is_none());
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_to_the_same_server_without_a_duplicate_login() {
    let lobby = Backend::start(spec("lobby")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby)], "")).await;
    let mut p = join(addr, "Again").await;
    let id = pumbo_identity::offline_uuid("Again");
    for _ in 0..5 {
        assert!(proxy.reconnect(id));
        next_login(&mut p).await;
    }
    assert_eq!(p.logins.len(), 6);
    lobby.with(|l| {
        assert_eq!(l.duplicates, 0, "the old connection closed first");
        assert_eq!(l.joins, 6);
    });
    assert!(p.disconnect.is_none());
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_next_server_keep_alives_are_answered_while_buffering() {
    let lobby = Backend::start(spec("lobby")).await;
    let slow = Backend::start(Spec {
        slow_config: Duration::from_secs(12),
        ..spec("slow")
    })
    .await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("slow", &slow)], "")).await;
    let mut p = join(addr, "Patient").await;
    // The client takes 4 s to leave the old server: the next one's
    // keep-alives in that time are answered by the proxy (§2.9).
    p.ack_delay = Duration::from_secs(4);
    p.command("server slow").await.unwrap();
    let n = p.logins.len();
    assert!(
        p.pump(Duration::from_secs(25), |p| p.logins.len() > n)
            .await
            .unwrap(),
        "{:?}",
        p.disconnect
    );
    slow.with(|l| {
        assert_eq!(l.missed_keep_alives, 0);
        assert!(l.config_keep_alives >= 30, "{}", l.config_keep_alives);
    });
    assert!(p.disconnect.is_none());
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn forced_hosts_and_the_version_message() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let cfg = config(
        &[("lobby", &lobby), ("games", &games)],
        "forced-hosts:\n  Games.Example.ORG: [games]\n",
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let mut o = JoinOptions::new("Forced");
    o.host = "games.example.org.".into();
    let p = Player::join(addr, module(PROTOCOL), o).await.unwrap();
    assert_eq!(
        proxy.find_player("forced").unwrap().server.as_deref(),
        Some("games")
    );
    p.close().await;
    proxy.stop();
    // No server speaks the client's protocol: the message says so.
    let cfg = config(&[("lobby", &lobby)], "").replace("protocol: 777", "protocol: 776");
    let (proxy, addr) = start_proxy(&cfg).await;
    let err = match Player::join(addr, module(PROTOCOL), JoinOptions::new("Old")).await {
        Err(e) => e.to_string(),
        Ok(_) => panic!("joined"),
    };
    assert!(
        err.contains("no server for Minecraft 26.3. Please join with 26.2."),
        "{err}"
    );
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn backend_transfers_are_blocked_or_become_switches() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Transferred").await;
    // Elsewhere: dropped, the player stays.
    lobby.ctl(Ctl::Transfer("evil.example".into(), 25565));
    lobby.ctl(Ctl::Payload("pumbo:after", vec![1]));
    assert!(
        p.pump(WAIT, |p| p.payloads.iter().any(|(c, _)| c == "pumbo:after"))
            .await
            .unwrap()
    );
    assert_eq!(transfers(&p), 0);
    assert!(p.disconnect.is_none());
    // To a server of this proxy: a switch inside the proxy.
    let to = games.addr;
    lobby.ctl(Ctl::Transfer(to.ip().to_string(), i32::from(to.port())));
    next_login(&mut p).await;
    assert_eq!(
        proxy.find_player("transferred").unwrap().server.as_deref(),
        Some("games")
    );
    assert_eq!(transfers(&p), 0);
    let metrics = proxy.metrics.render();
    assert!(
        metrics.contains("pumboprox_transfers_total{result=\"blocked\"} 1")
            && metrics.contains("pumboprox_transfers_total{result=\"switched\"} 1"),
        "{metrics}"
    );
    p.close().await;
    proxy.stop();

    // allow-transfers passes them on.
    let cfg = config(&[("lobby", &lobby)], "").replace(
        &format!("protocol: {PROTOCOL} }}"),
        &format!("protocol: {PROTOCOL}, allow-transfers: true }}"),
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let mut p = join(addr, "Allowed").await;
    lobby.ctl(Ctl::Transfer("elsewhere.example".into(), 25565));
    assert!(p.pump(WAIT, |p| transfers(p) == 1).await.unwrap());
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transfer_in_configuration_is_a_failed_connect() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let away = Backend::start(Spec {
        config_transfer: Some(("evil.example".into(), 25565)),
        ..spec("away")
    })
    .await;
    let to_lobby = Backend::start(Spec {
        config_transfer: Some((lobby.addr.ip().to_string(), i32::from(lobby.addr.port()))),
        ..spec("redirect")
    })
    .await;
    // Elsewhere: the next server in the list gets the player.
    let servers = [("away", &away), ("games", &games), ("lobby", &lobby)];
    let (proxy, addr) = start_proxy(&config(&servers, "")).await;
    let p = join(addr, "Configured").await;
    assert_eq!(
        proxy.find_player("configured").unwrap().server.as_deref(),
        Some("games")
    );
    assert_eq!(transfers(&p), 0);
    p.close().await;
    proxy.stop();
    // To a server of this proxy: the player goes there.
    let servers = [
        ("redirect", &to_lobby),
        ("games", &games),
        ("lobby", &lobby),
    ];
    let (proxy, addr) = start_proxy(&config(&servers, "")).await;
    let p = join(addr, "Redirected").await;
    assert_eq!(
        proxy.find_player("redirected").unwrap().server.as_deref(),
        Some("lobby")
    );
    assert_eq!(transfers(&p), 0);
    p.close().await;
    proxy.stop();
}

/// A server whose logins fail before it answers goes offline after three in
/// a row: players go to the next server without trying it first, it shows
/// as offline in the metrics, and it is still tried when nothing else is left.
#[tokio::test(flavor = "multi_thread")]
async fn a_failing_server_goes_offline_and_is_tried_last() {
    // Accepts and closes at once: the connection ends before the login.
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap();
    let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let t = tries.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = dead.accept().await {
            t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(s);
        }
    });
    let tries = move || tries.load(std::sync::atomic::Ordering::SeqCst);
    let survival = Backend::start(spec("survival")).await;
    let text = config(&[("survival", &survival)], "").replace(
        "routing:\n  try: [survival]",
        &format!(
            "  lobby: {{ address: \"{dead_addr}\", protocol: {PROTOCOL} }}\nrouting:\n  try: [lobby, survival]"
        ),
    );
    let (proxy, addr) = start_proxy(&text).await;
    for i in 0..3 {
        let p = join(addr, &format!("Early{i}")).await;
        assert_eq!(tries(), i + 1);
        p.close().await;
    }
    assert!(
        proxy
            .render_health()
            .contains("pumboprox_backend_online{server=\"lobby\"} 0"),
        "{}",
        proxy.render_health()
    );
    for i in 0..3 {
        let p = join(addr, &format!("Late{i}")).await;
        p.close().await;
    }
    assert_eq!(tries(), 3, "players skip the offline lobby");
    // With survival gone too, the lobby is tried anyway.
    proxy.backend_login("survival", false);
    proxy.backend_login("survival", false);
    proxy.backend_login("survival", false);
    let p = join(addr, "Last").await;
    assert!(
        tries() >= 4,
        "an offline server is still tried after the others"
    );
    p.close().await;
    // A login that gets through brings it back.
    proxy.backend_login("lobby", true);
    assert!(
        proxy
            .render_health()
            .contains("pumboprox_backend_online{server=\"lobby\"} 1")
    );
    proxy.stop();
}

/// Once its wait is over, an offline server is tried in its place by the
/// next player, also when a gate holds the player first: the gate's release
/// picks the servers, not the login before it. Takes about 5 s.
#[tokio::test(flavor = "multi_thread")]
async fn an_offline_server_is_tried_again_after_the_gates() {
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap();
    let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let t = tries.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = dead.accept().await {
            t.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(s);
        }
    });
    let survival = Backend::start(spec("survival")).await;
    let text = config(
        &[("survival", &survival)],
        "virtual:\n  test-gate: true\n  test-gate-seconds: 0\n",
    )
    .replace(
        "routing:\n  try: [survival]",
        &format!(
            "  lobby: {{ address: \"{dead_addr}\", protocol: {PROTOCOL} }}\nrouting:\n  try: [lobby, survival]"
        ),
    );
    let (proxy, addr) = start_proxy(&text).await;
    for _ in 0..pumbo_prox::health::FAILURES {
        proxy.backend_login("lobby", false);
    }
    tokio::time::sleep(Duration::from_millis(5200)).await;
    let mut p = join(addr, "AfterWait").await;
    assert!(p.pump(WAIT, |p| !p.maps.is_empty()).await.unwrap());
    p.command("gate release").await.unwrap();
    next_login(&mut p).await;
    assert_eq!(
        tries.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the lobby is tried first once its wait is over"
    );
    p.close().await;
    proxy.stop();
}
