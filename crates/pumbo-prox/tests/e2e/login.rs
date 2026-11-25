//! Status, login, forwarding, the PROXY header and the version range.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn status_and_legacy_ping() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (_proxy, addr) = start_proxy(&format!(
        "{}\nstatus:\n  motd: \"&6Pumbo &fE3\"\n  max-players: 42\n",
        config(backend, "")
    ))
    .await;
    for p in [767, 772, 777] {
        let (_, json) = pumbo_testclient::status(addr, module(p)).await.unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["version"]["protocol"], p);
        assert_eq!(v["players"]["max"], 42);
        assert!(
            v["version"]["name"]
                .as_str()
                .unwrap()
                .starts_with("PumboProx 1.21-26.3")
        );
    }
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(&[0xFE, 0x01]).await.unwrap();
    let mut reply = Vec::new();
    s.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply.first(), Some(&0xFF));
    let units: Vec<u16> = reply[3..]
        .chunks(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16(&units).unwrap();
    assert!(text.starts_with("§1\u{0}127\u{0}PumboProx"), "{text}");
    assert!(text.ends_with("\u{0}Pumbo E3\u{0}0\u{0}42"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_login_with_forwarding_proxy_header_and_keep_alives() {
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&with_proxy_protocol(
        &config(backend, ""),
        "true",
        "127.0.0.1/32",
    ))
    .await;
    let out = pumbo_testclient::run(
        addr,
        module(777),
        &SessionOptions {
            proxy_source: Some("203.0.113.7:4321".parse().unwrap()),
            idle: Duration::from_secs(2),
            ..opts("Steve")
        },
    )
    .await
    .unwrap();
    assert_eq!(out.ending, Ending::Finished, "{:?}", out.notes);
    assert!(out.encryption.is_none());
    assert!(out.keep_alives >= 5, "{}", out.keep_alives);
    wait_for("the backend log and the player gone", || {
        let l = log.lock().unwrap();
        !l.forwarded.is_empty() && l.keep_alive_answers.len() >= 5 && proxy.online() == 0
    })
    .await;
    let l = log.lock().unwrap();
    let f = &l.forwarded[0];
    assert_eq!(
        f.version, 4,
        "modern forwarding, lazy session (backend asked for 4)"
    );
    assert_eq!(f.ip, "203.0.113.7");
    assert_eq!(f.uuid, pumbo_identity::offline_uuid("Steve"));
    assert_eq!(f.name, "Steve");
    assert!(f.properties.is_empty());
    assert_eq!(
        l.keep_alive_answers.first(),
        Some(&1),
        "configuration keep-alive"
    );
    assert!(l.keep_alive_answers.len() >= 5);
    assert!(l.unknown_keep_alives.is_empty());
    assert_eq!(proxy.online(), 0, "player unregistered after leaving");
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_keep_alive_answers_and_duplicates_are_refused() {
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let (proxy, addr) = start_proxy(&config(backend, "")).await;
    let mut c = login_to_play(addr, "Alex").await;
    assert_eq!(proxy.online(), 1);
    c.send(&KeepAlive { id: 424_242 }).await.unwrap();
    // Same name again while online.
    let second = pumbo_testclient::run(addr, module(777), &opts("Alex"))
        .await
        .unwrap();
    match &second.ending {
        Ending::Disconnected(r) => assert!(r.contains("already connected"), "{r}"),
        other => panic!("{other:?}"),
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(log.lock().unwrap().unknown_keep_alives.is_empty());
    assert!(
        proxy
            .metrics
            .dropped_keep_alives
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 1
    );
}

/// A backend that accepts and never answers fails the login after
/// `limits.backend-login-timeout-ms`.
#[tokio::test(flavor = "multi_thread")]
async fn backend_login_timeout_is_configurable() {
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backend = silent.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((s, _)) = silent.accept().await {
            held.push(s);
        }
    });
    // With the Pumbox on, the player would wait there for the server.
    let (_p, addr) = start_proxy(&config(
        backend,
        "  backend-login-timeout-ms: 300\npumbox:\n  enabled: false",
    ))
    .await;
    let out = tokio::time::timeout(
        Duration::from_secs(5),
        pumbo_testclient::run(addr, module(777), &opts("Steve")),
    )
    .await
    .expect("the backend login timed out")
    .unwrap();
    assert_eq!(
        out.ending,
        Ending::Disconnected("No server is available right now.".into())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn backend_without_forwarding_or_with_other_secret_is_refused() {
    let (backend, _) = fake_backend(BackendOpts {
        ask: false,
        ..BackendOpts::default()
    })
    .await;
    // With the Pumbox on, the player would wait there for the server.
    let (_p, addr) = start_proxy(&config(backend, "pumbox:\n  enabled: false")).await;
    let out = pumbo_testclient::run(addr, module(777), &opts("Steve"))
        .await
        .unwrap();
    assert_eq!(
        out.ending,
        Ending::Disconnected("No server is available right now.".into())
    );

    let (backend, log) = fake_backend(BackendOpts {
        secret: "another-secret-another-secret".into(),
        ..BackendOpts::default()
    })
    .await;
    let (_p, addr) = start_proxy(&config(backend, "")).await;
    let out = pumbo_testclient::run(addr, module(777), &opts("Steve"))
        .await
        .unwrap();
    // The backend's refusal reaches the player.
    assert_eq!(out.ending, Ending::Disconnected("bad signature".into()));
    assert_eq!(log.lock().unwrap().rejected, ["bad signature"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn online_login_with_fake_sessionserver_forwards_textures() {
    let (mojang, mlog) = fake_mojang().await;
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let extra = format!(
        "\nauthentication:\n  service: mojang\n  session-server: \"{mojang}\"\n  profile-lookup: \"{mojang}/lookup\"\n"
    );
    let cfg = config(backend, "").replace("online-mode: false", "online-mode: true") + &extra;
    let (proxy, addr) = start_proxy(&cfg).await;
    let out = pumbo_testclient::run(addr, module(777), &opts("Notch"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished, "{:?}", out.notes);
    let enc = out.encryption.unwrap();
    assert!(enc.should_authenticate);
    assert_eq!(enc.public_key_len, 294, "RSA-2048 SubjectPublicKeyInfo");
    wait_for("the session check", || {
        !mlog.lock().unwrap().has_joined.is_empty() && !log.lock().unwrap().forwarded.is_empty()
    })
    .await;
    // The proxy asked with the hash the client computed.
    assert_eq!(
        mlog.lock().unwrap().has_joined,
        [("Notch".to_string(), enc.server_hash)]
    );
    let f = log.lock().unwrap().forwarded[0].clone();
    assert_eq!(f.uuid, premium_uuid("Notch").unwrap());
    assert_eq!(
        f.properties,
        [(
            "textures".to_string(),
            TEXTURES.to_string(),
            Some("c2lnbmF0dXJl".to_string())
        )]
    );
    // A name the sessionserver does not know is refused (HTTP 204).
    let out = pumbo_testclient::run(addr, module(777), &opts("Nobody"))
        .await
        .unwrap();
    match out.ending {
        Ending::Disconnected(r) => assert!(r.contains("unverified_username"), "{r}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        proxy
            .metrics
            .auth_failures
            .load(std::sync::atomic::Ordering::Relaxed),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn per_player_online_mode() {
    let (mojang, mlog) = fake_mojang().await;
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let extra = format!(
        "\nauthentication:\n  service: mojang\n  session-server: \"{mojang}\"\n  profile-lookup: \"{mojang}/lookup\"\n"
    );
    let cfg = config(backend, "").replace("online-mode: false", "online-mode: per-player") + &extra;
    let (proxy, addr) = start_proxy(&cfg).await;
    // Premium name: encryption request with should_authenticate.
    let out = pumbo_testclient::run(
        addr,
        module(777),
        &SessionOptions {
            stop_at_encryption: true,
            ..opts("jeb_")
        },
    )
    .await
    .unwrap();
    assert!(out.encryption.unwrap().should_authenticate);
    // Other names go offline without encryption.
    let out = pumbo_testclient::run(addr, module(777), &opts("Cracked1"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished);
    assert!(out.encryption.is_none());
    // Lookup outage: refused (fail-closed), never offline.
    let out = pumbo_testclient::run(addr, module(777), &opts("Broken"))
        .await
        .unwrap();
    match out.ending {
        Ending::Disconnected(r) => assert!(r.contains("Could not check your account"), "{r}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(mlog.lock().unwrap().lookups, ["jeb_", "Cracked1", "Broken"]);
    assert_eq!(log.lock().unwrap().forwarded.len(), 1);
    // Answers are kept by name in any letter case; failures are not.
    let out = pumbo_testclient::run(addr, module(777), &opts("cracked1"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished);
    let out = pumbo_testclient::run(
        addr,
        module(777),
        &SessionOptions {
            stop_at_encryption: true,
            ..opts("JEB_")
        },
    )
    .await
    .unwrap();
    assert!(out.encryption.unwrap().should_authenticate);
    // Too many requests (HTTP 429): refused and counted on its own.
    for name in ["Broken", "Limited", "Limited"] {
        let out = pumbo_testclient::run(addr, module(777), &opts(name))
            .await
            .unwrap();
        match out.ending {
            Ending::Disconnected(r) => assert!(r.contains("try again later"), "{r}"),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        mlog.lock().unwrap().lookups,
        ["jeb_", "Cracked1", "Broken", "Broken", "Limited", "Limited"]
    );
    let metrics = proxy.metrics.render();
    for line in [
        "pumboprox_premium_checks_total{result=\"cached\"} 2",
        "pumboprox_premium_checks_total{result=\"rate_limited\"} 2",
        "pumboprox_logins_total{result=\"auth_unavailable\"} 2",
    ] {
        assert!(metrics.contains(line), "{line}: {metrics}");
    }

    // encrypt-offline: offline players get an encryption request without authentication.
    let cfg = cfg.replace(
        "online-mode: per-player",
        "online-mode: false\n  encrypt-offline: true",
    );
    let (_p, addr) = start_proxy(&cfg).await;
    let out = pumbo_testclient::run(addr, module(777), &opts("Cracked2"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished, "{:?}", out.notes);
    assert!(!out.encryption.unwrap().should_authenticate);
}

#[tokio::test(flavor = "multi_thread")]
async fn proxy_header_only_from_trusted_addresses() {
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let cfg = with_proxy_protocol(&config(backend, ""), "optional", "10.0.0.0/8");
    let (_p, addr) = start_proxy(&cfg).await;
    // 127.0.0.1 is not trusted here: a PROXY header is just a broken handshake.
    let out = pumbo_testclient::run(
        addr,
        module(777),
        &SessionOptions {
            proxy_source: Some("198.51.100.1:1".parse().unwrap()),
            ..opts("Faker")
        },
    )
    .await
    .unwrap();
    assert_ne!(out.ending, Ending::Finished);
    let out = pumbo_testclient::run(addr, module(777), &opts("Plain"))
        .await
        .unwrap();
    assert_eq!(out.ending, Ending::Finished);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let l = log.lock().unwrap();
    assert_eq!(l.forwarded.len(), 1);
    assert_eq!(l.forwarded[0].ip, "127.0.0.1");
}

/// `proxy-protocol: true` (required): a direct connection from outside
/// `trusted-proxies` is refused before its handshake and counted.
#[tokio::test(flavor = "multi_thread")]
async fn required_proxy_header_refuses_direct_connections() {
    let (backend, log) = fake_backend(BackendOpts::default()).await;
    let cfg = with_proxy_protocol(&config(backend, ""), "true", "10.0.0.0/8");
    let (proxy, addr) = start_proxy(&cfg).await;
    for name in ["Direct", "Again"] {
        let out = pumbo_testclient::run(addr, module(777), &opts(name))
            .await
            .unwrap();
        assert_ne!(out.ending, Ending::Finished, "{name}");
    }
    assert_eq!(
        proxy
            .metrics
            .rejected_proxy_untrusted
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    assert!(log.lock().unwrap().forwarded.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_outside_the_range_are_refused() {
    let (backend, _) = fake_backend(BackendOpts::default()).await;
    let (_p, addr) = start_proxy(&config(backend, "")).await;
    for (protocol, expected) in [(778, "up to 26.3"), (766, "Use 1.21 to 26.3")] {
        let mut c = Client::connect(addr, module(777)).await.unwrap();
        c.send(&Intention {
            protocol,
            address: "localhost".into(),
            port: 25565,
            intent: 2,
        })
        .await
        .unwrap();
        c.phase = Phase::Login;
        c.send(&LoginStart {
            name: "Old".into(),
            uuid: Uuid::nil(),
        })
        .await
        .unwrap();
        let (k, f) = c.recv().await.unwrap();
        assert_eq!(k, Some(PacketKind::LoginDisconnect));
        let d: LoginDisconnect = c.decode(&f).unwrap();
        assert!(d.reason_json.contains(expected), "{}", d.reason_json);
    }
    // Every protocol of the range logs in (a backend per protocol is the vanilla matrix).
    let (_, json) = pumbo_testclient::status(addr, module(767)).await.unwrap();
    assert!(json.contains("767"));
}
