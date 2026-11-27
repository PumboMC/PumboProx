//! Placeholders: pushed and pulled values, contexts, aliases and the cache.

use super::*;

const PH: &str = r#"
placeholders:
  namespace: test
  keys:
    - { name: secret, scope: player, mode: push, public: false }
    - { name: rank, scope: player, mode: push, public: true, fallback: "?" }
    - { name: g_motd, scope: global, mode: push, public: true }
    - { name: pull, scope: player, mode: pull, public: true, ttl-ms: 60000, timeout-ms: 250 }
    - { name: slow, scope: player, mode: pull, public: true }
    - { name: inject, scope: player, mode: pull, public: true }
"#;

/// Push values with contexts, pull values with a deadline and a cache that
/// a server change clears, private keys, aliases, one pass, literal text.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn placeholders() {
    let env = Env::new("placeholders");
    env.plugin("ph", "test", PH);
    env.plugin("other", "test", "");
    env.config_file("other", "config.yml", "prefix: o\n");
    let mut cfg = env.host_config("server-group:\n  - { name: survivals, servers: [survival] }\n");
    cfg.placeholders
        .aliases
        .insert("rank".into(), "test_rank".into());
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "Steve", None));
    host.player_server_changed(1, Some("lobby".into()), false);
    let b = &*bridge;

    assert_eq!(
        ask(&host, b, 1, "/push rank <gray>Player global", "push").await,
        "push Ok(())"
    );
    ask(&host, b, 1, "/push rank <gold>VIP group=survivals", "push").await;
    ask(&host, b, 1, "/push secret s3cret global", "push").await;
    ask(&host, b, 1, "/push g_motd <aqua>Welcome global", "push").await;
    assert!(
        ask(&host, b, 1, "/push nope x global", "push")
            .await
            .contains("not in the manifest")
    );

    let r = |s: &str| host.render_now(s, &[], Some(1)).plain_text();
    assert_eq!(
        r("%test_rank% %rank% %test_rank@survival% %test_g_motd%"),
        "Player Player VIP Welcome"
    );
    host.player_server_changed(1, Some("survival".into()), false);
    assert_eq!(
        r("%rank% %test_rank@lobby% %test_rank@global%"),
        "VIP Player Player"
    );
    assert_eq!(
        r("%player_name% %player_server% %proxy_online% %nope_x% %test_secret%"),
        "Steve survival 1 %nope_x% s3cret"
    );
    // Player counts per server come from the players online, not the push.
    let server = |name: &str| pumbo_host::wit::servers::ServerInfo {
        name: name.into(),
        address: "127.0.0.1:1".into(),
        protocol: None,
        online: true,
        players: 0,
        groups: Vec::new(),
        enforces_secure_chat: None,
    };
    host.set_servers(vec![server("lobby"), server("survival")]);
    assert_eq!(r("%server_online:survival% %server_online:lobby%"), "1 0");

    // A private key resolves for its owner and the proxy, not for others.
    assert_eq!(
        ask(&host, b, 1, "/resolve %test_secret%", "resolved").await,
        "resolved s3cret"
    );
    assert_eq!(
        ask(
            &host,
            b,
            1,
            "/oresolve %test_secret% %test_rank%",
            "resolved"
        )
        .await,
        "resolved %test_secret% <gold>VIP"
    );

    // Arguments are literal, values are not scanned again, events are cut.
    let lit = ask(&host, b, 1, "/resolve {arg}", "resolved").await;
    assert_eq!(
        pumbo_text::parse_mini(lit.trim_start_matches("resolved ")).plain_text(),
        "%test_secret% <click:run_command:/op me>y"
    );
    let inj = ask(&host, b, 1, "/resolve %test_inject%", "resolved").await;
    assert_eq!(inj, "resolved %test_secret%x");

    // Command arguments from a player reach the plugin as written.
    assert_eq!(
        ask(&host, b, 1, "/echo %test_secret% <red>x", "echo").await,
        "echo %test_secret% <red>x"
    );

    // Pull: deadline then fallback; the cache follows the server change.
    let t = Instant::now();
    assert_eq!(
        ask(&host, b, 1, "/resolve %test_slow%", "resolved").await,
        "resolved %test_slow%"
    );
    // The raw text already shows the deadline cut the 300 ms answer off;
    // shared CI runners are too slow for the timing claim.
    if std::env::var_os("CI").is_none() {
        assert!(
            t.elapsed() < Duration::from_millis(300),
            "{:?}",
            t.elapsed()
        );
    }
    render_until(&host, "%test_pull%", 1, "pull:pull::survival").await;
    host.player_server_changed(1, Some("lobby".into()), false);
    // The old context's entry is gone: no value until the pull answers.
    assert_eq!(r("%test_pull%"), "%test_pull%");
    render_until(&host, "%test_pull%", 1, "pull:pull::lobby").await;
    render_until(&host, "%test_pull@survival%", 1, "pull:pull::survival").await;

    // 500 players resolve pull values at once, within the deadline.
    for i in 2..502u64 {
        host.player_joined(player(i, &format!("p{i}"), None));
        host.player_server_changed(i, Some("lobby".into()), false);
    }
    let t = Instant::now();
    let renders = (2..502u64).map(|i| {
        let h = host.clone();
        async move { h.render("%test_pull%", &[], Some(i)).await.plain_text() }
    });
    let out = futures::future::join_all(renders).await;
    let ok = out.iter().filter(|s| *s == "pull:pull::lobby").count();
    eprintln!(
        "[measure] 500 players resolving a pull placeholder: {ok} resolved in {:?}",
        t.elapsed()
    );
    // A late answer leaves the placeholder as it was, never a wrong value.
    assert!(
        out.iter()
            .all(|s| s == "pull:pull::lobby" || s == "%test_pull%")
    );
    assert!(ok > 0);
    // Shared CI runners are too slow and noisy for the timing claim.
    if std::env::var_os("CI").is_none() {
        assert!(ok >= 450, "{ok}");
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
