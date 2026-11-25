//! The handshake, pairing, the `pumbo:bridge` service, attacks and held teleports.

use super::*;

#[tokio::test]
async fn pairs_by_ping_and_serves_plugins() {
    let mut s = setup("pair", 5000).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    assert_eq!(fb.pair(&mut s.lobby).await, "lobby");
    let status = s.bridge.status(None);
    // Servers in name order: creative, lobby, survival.
    assert_eq!(status[1].state, api::State::Connected, "{status:?}");
    assert_eq!(status[1].bridge, "0.1.0-test");
    assert_eq!(status[2].state, api::State::None, "survival has no bridge");

    // A command goes to the bridge and its answer back to the plugin.
    let b = s.bridge.clone();
    let task = tokio::spawn(async move {
        call(&b, "pumbo-core", method::SET_GAMEMODE, &gamemode("lobby")).await
    });
    let (id, m, args) = fb.command().await.unwrap();
    assert_eq!(m, method::SET_GAMEMODE);
    let got: api::SetGamemode = args.deserialized().unwrap();
    assert_eq!(got.mode, GameMode::Creative);
    fb.ok(id).await;
    assert!(task.await.unwrap().is_ok());

    // An error code of the bridge reaches the plugin.
    let b = s.bridge.clone();
    let task = tokio::spawn(async move {
        call(&b, "pumbo-core", method::SET_GAMEMODE, &gamemode("lobby")).await
    });
    let (id, _, _) = fb.command().await.unwrap();
    fb.send(&Msg::Res {
        id,
        ok: None,
        err: Some(err::NO_PLAYER.into()),
        detail: None,
    })
    .await;
    assert_eq!(rejected(&task.await.unwrap()), err::NO_PLAYER);

    let r = call(
        &s.bridge,
        "pumbo-core",
        method::SET_GAMEMODE,
        &gamemode("survival"),
    )
    .await;
    assert_eq!(rejected(&r), err::NO_BRIDGE, "no bridge there: at once");
    let r = call(&s.bridge, "other", method::SET_GAMEMODE, &gamemode("lobby")).await;
    assert_eq!(
        rejected(&r),
        err::NOT_ALLOWED,
        "commands: trusted plugins only"
    );
    let r = call(
        &s.bridge,
        "other",
        method::PERM_SET,
        &api::PermSet::default(),
    )
    .await;
    assert_eq!(rejected(&r), err::NOT_ALLOWED, "perm-set is the proxy's");
    let r = call(&s.bridge, "other", "nonsense", &()).await;
    assert_eq!(r, Err(ServiceError::UnknownMethod));
    let fly = api::Fly {
        player: Uuid::from_u128(1),
        allow: true,
        flying: None,
        speed: None,
        server: Some("lobby".into()),
    };
    let r = call(&s.bridge, "pumbo-core", method::FLY, &fly).await;
    assert_eq!(rejected(&r), err::UNSUPPORTED, "not in the bridge's caps");

    // Queries are open to any plugin that uses the service.
    let b = s.bridge.clone();
    let task = tokio::spawn(async move {
        let q = api::QServer {
            server: Some("lobby".into()),
        };
        call(&b, "other", method::Q_SERVER, &q).await
    });
    let (id, m, _) = fb.command().await.unwrap();
    assert_eq!(m, method::Q_SERVER);
    let info = api::ServerInfo {
        tps: 20.0,
        mspt: 3.5,
        players: 0,
        worlds: Vec::new(),
    };
    fb.send(&Msg::Res {
        id,
        ok: Some(wire::value(&info).unwrap()),
        err: None,
        detail: None,
    })
    .await;
    let out = task.await.unwrap().unwrap();
    let back: api::ServerInfo = ciborium::from_reader(out.as_slice()).unwrap();
    assert_eq!(back, info);
    let st = call(&s.bridge, "other", method::STATUS, &api::Status::default())
        .await
        .unwrap();
    let st: Vec<api::ServerStatus> = ciborium::from_reader(st.as_slice()).unwrap();
    assert_eq!(st.len(), 3);
    drop(s.proxy);
}

#[tokio::test]
async fn refuses_a_wrong_key_and_a_replayed_frame() {
    let mut s = setup("attack", 5000).await;
    let mut bad = FakeBridge::connect(s.addr, &[0x5a; 32]).await.unwrap();
    assert!(bad.recv().await.is_none(), "wrong key: the proxy closes");
    assert_eq!(s.bridge.status(Some("lobby"))[0].state, api::State::None);

    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    assert_eq!(fb.pair(&mut s.lobby).await, "lobby");
    let frame = fb.codec.encode(&Msg::Pong).unwrap();
    fb.sock.write_all(&frame).await.unwrap();
    fb.sock.write_all(&frame).await.unwrap();
    assert!(fb.recv().await.is_none(), "replayed frame: session ends");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(s.bridge.status(Some("lobby"))[0].state, api::State::Lost);
    let r = call(
        &s.bridge,
        "pumbo-core",
        method::SET_GAMEMODE,
        &gamemode("lobby"),
    )
    .await;
    assert_eq!(rejected(&r), err::NO_BRIDGE);

    // A bridge that never matches a server is closed after three rounds is
    // too slow for a test; a client on the bridge port without the
    // handshake is dropped after 5 s.
    let mut idle = TcpStream::connect(s.addr).await.unwrap();
    let mut b = [0u8; 1];
    let r = tokio::time::timeout(Duration::from_secs(8), idle.read(&mut b)).await;
    assert!(matches!(r, Ok(Ok(0))), "{r:?}");
}

#[tokio::test]
async fn timeout_disconnect_and_reconnect() {
    let mut s = setup("timeout", 300).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let r = call(
        &s.bridge,
        "pumbo-core",
        method::SET_GAMEMODE,
        &gamemode("lobby"),
    )
    .await;
    assert_eq!(rejected(&r), err::TIMEOUT);
    let _late = fb.command().await.unwrap();

    let b = s.bridge.clone();
    let task = tokio::spawn(async move {
        call(&b, "pumbo-core", method::SET_GAMEMODE, &gamemode("lobby")).await
    });
    let _ = fb.command().await.unwrap();
    drop(fb);
    assert_eq!(rejected(&task.await.unwrap()), err::DISCONNECTED);

    // The bridge comes back (new connection, new nonces) and pairs again.
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    while s.lobby.try_recv().is_ok() {}
    assert_eq!(fb.pair(&mut s.lobby).await, "lobby");
    let b = s.bridge.clone();
    let task = tokio::spawn(async move {
        call(&b, "pumbo-core", method::SET_GAMEMODE, &gamemode("lobby")).await
    });
    let (id, _, _) = fb.command().await.unwrap();
    fb.ok(id).await;
    assert!(task.await.unwrap().is_ok());
}

/// A bridge that stops answering (its server froze) is closed once the
/// silence runs out (15 s, here 1.5 s), and the log says why.
#[tokio::test]
async fn silent_bridge_is_closed_with_the_reason() {
    logs();
    let bridge = "  command-timeout-ms: 5000\n  test-silence-ms: 1500\n";
    let mut s = setup_bridge("silent", bridge, None).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    assert_eq!(fb.pair(&mut s.survival).await, "survival");
    // From here on the bridge reads nothing and sends nothing.
    let mut rest = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(10), fb.sock.read_to_end(&mut rest)).await;
    assert!(end.is_ok(), "the proxy closes a silent bridge");
    assert!(
        logged("bridge on survival closed: silent for 1.5 s").await,
        "{}",
        logs()
    );
    assert_eq!(s.bridge.status(Some("survival"))[0].state, api::State::Lost);
}

#[tokio::test]
async fn teleports_wait_for_the_client() {
    let mut s = setup("tp", 5000).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let player = Uuid::from_u128(42);
    let profile = GameProfile {
        id: player,
        name: "Steve".into(),
        properties: Vec::new(),
    };
    let (_guard, _rx) = s.proxy.register_player(&profile, s.addr).unwrap();
    let gate = s.proxy.teleport_gate(player).unwrap();
    gate.send_replace(Tp::Awaiting(3));
    let tp = |x: f64| api::Teleport {
        player,
        to: api::Target::Pos(api::Pos {
            world: "minecraft:overworld".into(),
            x,
            y: 64.0,
            z: 0.0,
            yaw: None,
            pitch: None,
        }),
        server: Some("lobby".into()),
    };
    let (b1, b2) = (s.bridge.clone(), s.bridge.clone());
    let (t1, t2) = (tp(1.0), tp(2.0));
    let watchers = gate.receiver_count();
    let first = tokio::spawn(async move { call(&b1, "pumbo-core", method::TELEPORT, &t1).await });
    // The first teleport is held once it watches the gate.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while gate.receiver_count() == watchers {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the first teleport is not held"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let second = tokio::spawn(async move { call(&b2, "pumbo-core", method::TELEPORT, &t2).await });
    assert_eq!(rejected(&first.await.unwrap()), err::SUPERSEDED);
    // Nothing reached the bridge while the client had a teleport to confirm.
    let early = tokio::time::timeout(Duration::from_millis(300), fb.command()).await;
    assert!(early.is_err(), "held: {early:?}");
    gate.send_replace(Tp::Confirmed(tokio::time::Instant::now()));
    let (id, m, args) = fb.command().await.unwrap();
    assert_eq!(m, method::TELEPORT);
    let got: api::Teleport = args.deserialized().unwrap();
    assert_eq!(got, tp(2.0));
    assert!(
        matches!(*gate.borrow(), Tp::Sent(_)),
        "the next one waits for its position"
    );
    fb.ok(id).await;
    assert!(second.await.unwrap().is_ok());
}

/// Takes the full 10 s of the hold.
#[tokio::test]
async fn a_held_teleport_expires() {
    let mut s = setup("expire", 60_000).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let player = Uuid::from_u128(43);
    let profile = GameProfile {
        id: player,
        name: "Alex".into(),
        properties: Vec::new(),
    };
    let (_guard, _rx) = s.proxy.register_player(&profile, s.addr).unwrap();
    s.proxy
        .teleport_gate(player)
        .unwrap()
        .send_replace(Tp::Awaiting(1));
    let t = api::Teleport {
        player,
        to: api::Target::Spawn(None),
        server: Some("lobby".into()),
    };
    let r = call(&s.bridge, "pumbo-core", method::TELEPORT, &t).await;
    assert_eq!(rejected(&r), err::EXPIRED);
}

/// `/pumbo bridge`: one row per server; two with a bridge, one whose bridge
/// has a wrong key; `key` only with the right.
#[tokio::test]
async fn status_table() {
    let mut s = setup("table", 5000).await;
    let mut lobby = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    assert_eq!(lobby.pair(&mut s.lobby).await, "lobby");
    let mut survival = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    while s.survival.try_recv().is_ok() {}
    assert_eq!(survival.pair(&mut s.survival).await, "survival");
    let mut bad = FakeBridge::connect(s.addr, &[1; 32]).await.unwrap();
    assert!(bad.recv().await.is_none());

    let lines = s.bridge.admin(&[], true, false);
    let plain: Vec<String> = lines.iter().map(|l| pumbo_prox::bridge::plain(l)).collect();
    assert_eq!(
        plain.len(),
        5,
        "title, column names, three servers: {plain:#?}"
    );
    assert!(plain[1].starts_with("server"), "{plain:#?}");
    let row = |name: &str| plain.iter().find(|l| l.starts_with(name)).unwrap().clone();
    assert!(row("creative").contains("rejected"), "{plain:#?}");
    assert!(row("creative").contains("key"), "the reason: {plain:#?}");
    assert!(row("lobby").contains("connected") && row("lobby").contains("0.1.0-test / 1.0"));
    assert!(row("survival").contains("connected"));
    // Console columns line up.
    let col = |l: &str| l.find("connected").or_else(|| l.find("rejected")).unwrap();
    assert_eq!(col(&row("lobby")), col(&row("creative")));
    // Chat lines are text tags with the host styles.
    assert!(lines.iter().any(|l| l.contains("<ok>connected</ok>")));
    assert!(lines.iter().any(|l| l.contains("<err>rejected</err>")));

    let key = s.bridge.admin(&["key".into()], false, false);
    assert!(key[0].contains("<err>") && !key.concat().contains(&wire::key_hex(&s.key)));
    let key = s.bridge.admin(&["key".into()], true, true);
    assert!(key.concat().contains(&wire::key_hex(&s.key)));
    drop((lobby, survival));
}
