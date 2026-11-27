//! A plugin's life: panics and restarts, unloading, gates and reload.

use super::*;

/// A panic during a gate denies the player (never passes), the plugin
/// restarts; repeated failures disable it and close logins until a reload.
#[tokio::test(flavor = "multi_thread")]
async fn panic_denies_gate_and_restarts() {
    let env = Env::new("panic");
    env.plugin(
        "auth",
        "test",
        "events: [gate]\ngate: { name: auth, priority: 100 }",
    );
    env.config_file("auth", "config.yml", "report: 99\n");
    let mut cfg = env.host_config("");
    cfg.plugins.required_gates = vec!["auth".into()];
    cfg.plugins.max_failures = 3;
    let (host, bridge) = start(cfg).await;
    assert!(host.login_open().is_ok());
    host.player_joined(player(99, "reporter", None));
    host.player_joined(player(1, "slow_a", None));
    let h = host.clone();
    let gate = tokio::spawn(async move { h.run_gates(1).await });
    wait_for("the gate of slow_a", LONG, || {
        bridge.messages(99).iter().any(|m| m == "gate slow_a")
    })
    .await;
    assert_eq!(
        host.dispatch_command(CommandSender::Console, "/panic"),
        CommandOutcome::Handled
    );
    let r = tokio::time::timeout(LONG, gate).await.unwrap().unwrap();
    assert!(matches!(r, GateOutcome::Deny(_)), "{r:?}");

    wait_status(&host, "auth", LONG, |s| *s == Status::Running).await;
    host.player_joined(player(2, "b", None));
    assert_eq!(host.run_gates(2).await, GateOutcome::Pass);
    host.player_joined(player(3, "deny_c", None));
    assert!(matches!(host.run_gates(3).await, GateOutcome::Deny(_)));

    for _ in 0..2 {
        wait_status(&host, "auth", LONG, |s| *s == Status::Running).await;
        assert_eq!(
            fail_by(&host, "auth", CommandSender::Console, "/panic").await,
            CommandOutcome::Handled
        );
    }
    let s = wait_status(&host, "auth", LONG, |s| matches!(s, Status::Disabled(_))).await;
    eprintln!("[result] after 3 failures: {s:?}");
    let closed = host.login_open().unwrap_err();
    assert!(closed.plain_text().contains("temporarily unavailable"));
    assert!(matches!(host.run_gates(2).await, GateOutcome::Deny(_)));
    let pre = host
        .on_pre_login(PreLoginEvent {
            connection: connection(),
            name: "x".into(),
            claimed_uuid: None,
        })
        .await;
    assert!(matches!(pre, PreLogin::Deny(_)));

    host.reload_plugin("auth").await.unwrap();
    assert!(host.login_open().is_ok());
    assert_eq!(host.run_gates(2).await, GateOutcome::Pass);
}

/// `/prox plugins unload|load|reload <id>`: unloading the gate that holds a
/// player denies it (never a pass) and closes logins until `load`; players
/// need `pumbo.proxy.plugins.manage`.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_command_unloads_and_loads() {
    let env = Env::new("plugin-cmd");
    env.plugin("auth", "test", "events: [gate]\ngate: { name: auth }");
    env.config_file("auth", "config.yml", "report: 99\n");
    let mut cfg = env.host_config("");
    cfg.plugins.required_gates = vec!["auth".into()];
    let (host, bridge) = start(cfg).await;
    let words = |l: &str| l.split(' ').map(str::to_string).collect::<Vec<_>>();
    let admin = |line: &str| host.proxy_admin(CommandSender::Console, &words(line));
    host.player_joined(player(99, "reporter", None));
    host.player_joined(player(1, "never_a", None));
    let h = host.clone();
    let gate = tokio::spawn(async move { h.run_gates(1).await });
    wait_for("the gate of never_a", LONG, || {
        bridge.messages(99).iter().any(|m| m == "gate never_a")
    })
    .await;
    assert_eq!(admin("plugin unload auth"), CommandOutcome::Handled);
    let r = tokio::time::timeout(LONG, gate).await.unwrap().unwrap();
    assert!(matches!(r, GateOutcome::Deny(_)), "{r:?}");
    wait_status(&host, "auth", LONG, |s| matches!(s, Status::Disabled(_))).await;
    assert!(host.login_open().is_err());
    // A later unload changes nothing, a player without the node is refused.
    admin("plugin unload auth");
    assert!(matches!(
        host.proxy_admin(CommandSender::Player(1), &words("plugin load auth")),
        CommandOutcome::Refused(_)
    ));
    assert!(matches!(
        admin("plugin load nope"),
        CommandOutcome::Reply(_)
    ));
    assert_eq!(admin("plugin load auth"), CommandOutcome::Handled);
    wait_status(&host, "auth", LONG, |s| *s == Status::Running).await;
    assert!(host.login_open().is_ok());
    host.player_joined(player(2, "b", None));
    assert_eq!(host.run_gates(2).await, GateOutcome::Pass);
}

/// Gate timeout from the proxy config is a hard limit: a slow gate denies.
#[tokio::test(flavor = "multi_thread")]
async fn gate_deadline_and_hold() {
    let env = Env::new("gate-deadline");
    env.plugin("auth", "test", "events: [gate]\ngate: { name: auth }");
    let mut cfg = env.host_config("");
    // Long enough for the 50 ms hold on a busy runner, short of the 5 s slow gate.
    cfg.plugins.gate_timeouts.insert("auth".into(), 2_000);
    let (host, _) = start(cfg).await;
    host.player_joined(player(1, "slow_a", None));
    let t = Instant::now();
    // The slow gate would pass after 5 s: a deny is the deadline.
    assert!(matches!(host.run_gates(1).await, GateOutcome::Deny(_)));
    assert!(t.elapsed() >= Duration::from_millis(1_900));
    // hold + release after 50 ms passes; hold without release times out.
    host.player_joined(player(2, "hold_b", None));
    assert_eq!(host.run_gates(2).await, GateOutcome::Pass);
    host.player_joined(player(3, "never_c", None));
    let t = Instant::now();
    assert!(matches!(host.run_gates(3).await, GateOutcome::Deny(_)));
    assert!(t.elapsed() >= Duration::from_millis(1_900));
}

/// A required gate whose module is missing closes logins, and its sensitive
/// commands are swallowed instead of going to a backend.
#[tokio::test(flavor = "multi_thread")]
async fn missing_required_gate_closes_logins() {
    let env = Env::new("missing");
    env.plugin(
        "auth",
        "",
        "events: [gate]\ngate: { name: auth }\nsensitive-commands: [login, l]",
    );
    let mut cfg = env.host_config("");
    cfg.plugins.required_gates = vec!["auth".into()];
    let (host, _) = start(cfg).await;
    assert_eq!(host.plugin("auth").unwrap().status(), Status::Missing);
    assert!(host.login_open().is_err());
    let pre = host
        .on_pre_login(PreLoginEvent {
            connection: connection(),
            name: "x".into(),
            claimed_uuid: None,
        })
        .await;
    assert!(matches!(pre, PreLogin::Deny(_)));
    host.player_joined(player(1, "x", None));
    assert!(matches!(host.run_gates(1).await, GateOutcome::Deny(_)));
    for line in ["/login secret", "/L secret", "login"] {
        assert!(
            matches!(
                host.dispatch_command(CommandSender::Player(1), line),
                CommandOutcome::Refused(_)
            ),
            "{line}"
        );
    }
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/spawn"),
        CommandOutcome::NotOurs
    );

    // A required gate nobody declares closes logins too.
    let env = Env::new("missing2");
    let mut cfg = env.host_config("");
    cfg.plugins.required_gates = vec!["filter".into()];
    cfg.plugins.required_plugins = vec!["pumbo-bans".into()];
    let (host, _) = start(cfg).await;
    assert!(host.login_open().is_err());
}

/// Reloading a gate under 200 bots: bots the gate denies are never let in,
/// the others wait in the gate's queue and pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reload_under_load_has_no_window() {
    let env = Env::new("reload");
    env.plugin("auth", "test", "events: [gate]\ngate: { name: auth }");
    let mut cfg = env.host_config("");
    cfg.plugins.required_gates = vec!["auth".into()];
    let (host, _) = start(cfg).await;
    for i in 1..=200u64 {
        let name = if i % 2 == 0 {
            format!("deny_{i}")
        } else {
            format!("ok_{i}")
        };
        host.player_joined(player(i, &name, None));
    }
    let until = Instant::now() + Duration::from_secs(3);
    let leaked = Arc::new(AtomicU64::new(0));
    let refused = Arc::new(AtomicU64::new(0));
    let passed = Arc::new(AtomicU64::new(0));
    let mut tasks = Vec::new();
    for i in 1..=200u64 {
        let (host, leaked, refused, passed) = (
            host.clone(),
            leaked.clone(),
            refused.clone(),
            passed.clone(),
        );
        tasks.push(tokio::spawn(async move {
            while Instant::now() < until {
                let r = host.run_gates(i).await;
                match (i % 2 == 0, r) {
                    (true, GateOutcome::Pass) => leaked.fetch_add(1, Ordering::Relaxed),
                    (false, GateOutcome::Deny(_)) => refused.fetch_add(1, Ordering::Relaxed),
                    (false, GateOutcome::Pass) => passed.fetch_add(1, Ordering::Relaxed),
                    _ => 0,
                };
            }
        }));
    }
    for _ in 0..2 {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let t = Instant::now();
        host.reload_plugin("auth").await.unwrap();
        eprintln!("[measure] gate reload under load: {:?}", t.elapsed());
    }
    for t in tasks {
        t.await.unwrap();
    }
    eprintln!(
        "[result] passed {}, refused while reloading {}, leaked {}",
        passed.load(Ordering::Relaxed),
        refused.load(Ordering::Relaxed),
        leaked.load(Ordering::Relaxed)
    );
    assert_eq!(leaked.load(Ordering::Relaxed), 0);
    assert!(passed.load(Ordering::Relaxed) > 0);
}
