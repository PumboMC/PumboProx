//! The service registry and its limits, the bus, and load with services.

use super::*;

/// Two plugins calling each other's services: a cycle A→B→A within the
/// depth, then `too-deep`; errors as values; the caller keeps working while
/// a provider is slow, loops or switches its service off.
#[tokio::test(flavor = "multi_thread")]
async fn services_cycle_and_errors() {
    let env = Env::new("services");
    env.plugin(
        "svc-a",
        "test",
        "provides:\n  - { service: \"test:a\", version: \"1.0\" }\nuses:\n  - { service: \"test:b\", version: \"1.0\" }",
    );
    env.plugin(
        "svc-b",
        "test",
        "provides:\n  - { service: \"test:b\", version: \"1.0\" }\nuses:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.config_file(
        "svc-a",
        "config.yml",
        "prefix: a\npeer: test:b\nreport: 1\n",
    );
    env.config_file(
        "svc-b",
        "config.yml",
        "prefix: b\npeer: test:a\nreport: 1\n",
    );
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let b = &*bridge;

    assert_eq!(
        ask(&host, b, 1, "/acall test:b ping 7", "call").await,
        "call ok 7"
    );
    let deep = ask(&host, b, 1, "/acall test:b ping 20", "call").await;
    assert!(deep.contains("toodeep"), "{deep}");
    assert!(
        ask(&host, b, 1, "/acall test:x ping 1", "call")
            .await
            .contains("notdeclared")
    );
    assert!(
        ask(&host, b, 1, "/acall test:b nosuch 0", "call")
            .await
            .contains("unknownmethod")
    );
    assert!(
        ask(&host, b, 1, "/acall test:b size 300000", "call")
            .await
            .contains("toolarge")
    );

    // A slow provider: the caller gets `timeout` and answers meanwhile.
    let h = host.clone();
    let br = bridge.clone();
    let slow = tokio::spawn(async move { ask(&h, &br, 1, "/acall test:b slow 0", "call").await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(ask(&host, b, 1, "/aecho alive", "echo").await, "echo alive");
    // Answered while the call still waits for its 1 s timeout.
    assert!(!slow.is_finished());
    assert!(slow.await.unwrap().contains("timeout"));

    // A provider in an endless loop traps: `provider-failed`, it restarts,
    // consumers get `on-service-changed` both ways.
    bridge.clear();
    // The caller waits up to 30 s, so the provider's time budget ends the
    // call, not the caller's one-second default, however slow the machine.
    assert!(
        ask(&host, b, 1, "/acall test:b spin 0 30000", "call")
            .await
            .contains("providerfailed")
    );
    wait_for("changed none", LONG, || {
        bridge
            .messages(1)
            .iter()
            .any(|m| m == "changed test:b none")
    })
    .await;
    wait_status(&host, "svc-b", LONG, |s| *s == Status::Running).await;
    wait_for("changed 1.0", LONG, || {
        bridge.messages(1).iter().any(|m| m == "changed test:b 1.0")
    })
    .await;
    assert_eq!(
        ask(&host, b, 1, "/acall test:b ping 1", "call").await,
        "call ok 1"
    );

    // The provider switches its service off: `unavailable` at once.
    assert_eq!(
        ask(&host, b, 1, "/bavail test:b off", "avail").await,
        "avail Ok(())"
    );
    assert_eq!(
        ask(&host, b, 1, "/alookup test:b", "lookup").await,
        "lookup None"
    );
    let t = Instant::now();
    assert!(
        ask(&host, b, 1, "/acall test:b ping 1", "call")
            .await
            .contains("unavailable")
    );
    // The reply tells "unavailable" from a timeout; the bound catches a hang.
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(
        ask(&host, b, 1, "/bavail test:a off", "avail")
            .await
            .contains("not in provides")
    );
    ask(&host, b, 1, "/bavail test:b on", "avail").await;
    assert_eq!(
        ask(&host, b, 1, "/alookup test:b", "lookup").await,
        "lookup Some(\"1.0\")"
    );
}

/// Missing providers, versions, provider choice and the reserved namespace.
#[tokio::test(flavor = "multi_thread")]
async fn services_registry_rules() {
    let env = Env::new("registry");
    env.plugin(
        "prov",
        "test",
        "provides:\n  - { service: \"test:a\", version: \"1.2\" }",
    );
    env.plugin(
        "opt",
        "test",
        "uses:\n  - { service: \"test:missing\", version: \"1.0\" }\n  - { service: \"test:a\", version: \"1.3\" }",
    );
    env.plugin(
        "strict",
        "test",
        "uses:\n  - { service: \"test:a\", version: \"1.3\", required: true }",
    );
    env.config_file("opt", "config.yml", "prefix: o\n");
    env.config_file("strict", "config.yml", "prefix: s\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let t = Instant::now();
    assert!(
        ask(&host, &bridge, 1, "/ocall test:missing ping 1", "call")
            .await
            .contains("unavailable")
    );
    // The reply tells "unavailable" from a timeout; the bound catches a hang.
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(
        ask(&host, &bridge, 1, "/ocall test:a ping 1", "call")
            .await
            .contains("incompatible")
    );
    let s = host.plugin("strict").unwrap().status();
    let Status::Disabled(why) = s else {
        panic!("{s:?}")
    };
    assert!(why.contains("1.3 needed"), "{why}");

    // Two providers need a choice.
    let env = Env::new("registry-choice");
    env.plugin(
        "p1",
        "test",
        "provides:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.plugin(
        "p2",
        "test",
        "provides:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.config_file("p2", "config.yml", "prefix: x\n");
    let err = Host::start(env.host_config(""), Arc::new(FakeBridge::default()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("p1, p2"), "{err}");
    let cfg = env.host_config("services:\n  providers: { \"test:a\": p2 }\n");
    assert!(
        Host::start(cfg, Arc::new(FakeBridge::default()))
            .await
            .is_ok()
    );

    // `pumbo:` is reserved.
    let env = Env::new("registry-pumbo");
    env.plugin(
        "evil",
        "test",
        "provides:\n  - { service: \"pumbo:accounts\", version: \"1.0\" }",
    );
    let err = Host::start(env.host_config(""), Arc::new(FakeBridge::default()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("reserved"), "{err}");
}

fn rss_kb() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// 10 000 calls at once: the limits answer `overloaded` at once and memory
/// stays bounded; the provider and the caller keep working.
#[tokio::test(flavor = "multi_thread")]
async fn flood_of_calls_is_overloaded() {
    let env = Env::new("flood");
    env.plugin(
        "prov",
        "test",
        "provides:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.plugin(
        "caller",
        "test",
        "uses:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.config_file("caller", "config.yml", "prefix: c\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let before = rss_kb();
    let t = Instant::now();
    let r = ask(&host, &bridge, 1, "/cflood 10000 test:a", "flood").await;
    eprintln!(
        "[measure] flood of 10000 calls: {r} in {:?}, RSS +{} KB",
        t.elapsed(),
        rss_kb().saturating_sub(before)
    );
    let overloaded: usize = r
        .split_whitespace()
        .find_map(|w| w.strip_prefix("overloaded="))
        .unwrap()
        .parse()
        .unwrap();
    assert!(overloaded >= 10_000 - 64, "{r}");
    assert!(rss_kb().saturating_sub(before) < 200 * 1024);
    assert_eq!(ask(&host, &bridge, 1, "/echo ok", "echo").await, "echo ok");
}

/// Bus: order per publisher, overflow of a slow subscriber, topics outside
/// `publishes` and `pumbo:` topics of other plugins refused.
#[tokio::test(flavor = "multi_thread")]
async fn bus_events() {
    let env = Env::new("bus");
    env.plugin(
        "pub",
        "test",
        "publishes: [\"test:tick@1.0\", \"pumbo:skin-changed@1.0\"]",
    );
    env.plugin("sub", "test", "subscribes: [\"test:tick@1.0\"]");
    env.plugin("slow", "test", "subscribes: [\"test:tick@1.0\"]");
    env.config_file("sub", "config.yml", "prefix: s\nreport: 1\n");
    env.config_file(
        "slow",
        "config.yml",
        "prefix: w\nreport: 2\nbus_sleep_ms: 200\n",
    );
    let mut cfg = env.host_config("");
    cfg.services.bus_queue = 200;
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", None));
    host.player_joined(player(2, "b", None));
    assert_eq!(
        ask(&host, &bridge, 1, "/pub test:tick@1.0 100", "pub").await,
        "pub 100 None"
    );
    wait_for("100 events", LONG, || {
        bridge
            .messages(1)
            .iter()
            .filter(|m| m.starts_with("bus "))
            .count()
            >= 100
    })
    .await;
    let got: Vec<String> = bridge
        .messages(1)
        .into_iter()
        .filter(|m| m.starts_with("bus "))
        .collect();
    let want: Vec<String> = (0..100)
        .map(|i| format!("bus test:tick {i} from pub"))
        .collect();
    assert_eq!(got, want);
    // 400 more: the slow subscriber (200 ms per event, queue 200) drops some.
    ask(&host, &bridge, 1, "/pub test:tick@1.0 400", "pub").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let dropped: u64 = host
        .render_metrics()
        .lines()
        .find_map(|l| l.strip_prefix("pumbo_bus_dropped_total "))
        .and_then(|v| v.parse().ok())
        .unwrap();
    eprintln!("[result] bus: {dropped} events dropped for the slow subscriber (queue 200)");
    assert!(dropped >= 100, "{dropped}");

    let other = ask(&host, &bridge, 1, "/pub test:other@1.0 1", "pub").await;
    assert!(other.contains("not in publishes"), "{other}");
    let pumbo = ask(&host, &bridge, 1, "/pub pumbo:skin-changed@1.0 1", "pub").await;
    assert!(pumbo.contains("only pumbo-skins"), "{pumbo}");
}

/// Plan §4.4 item 9 with services: `connect` from `on-server-connect`,
/// command registration, chat to itself, service cycles A→B→A beyond the
/// depth, a provider that loops and one that never answers — all at once.
/// `PUMBO_LOAD_PLAYERS` and `PUMBO_LOAD_SECS` set the size (plan: 500, 600).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn load_with_services() {
    let env = Env::new("load");
    env.plugin(
        "svc-a",
        "test",
        "events: [server-connect, chat]\nprovides:\n  - { service: \"test:a\", version: \"1.0\" }\nuses:\n  - { service: \"test:b\", version: \"1.0\" }\n  - { service: \"test:bad\", version: \"1.0\" }",
    );
    env.plugin(
        "svc-b",
        "test",
        "provides:\n  - { service: \"test:b\", version: \"1.0\" }\nuses:\n  - { service: \"test:a\", version: \"1.0\" }",
    );
    env.plugin(
        "bad",
        "test",
        "provides:\n  - { service: \"test:bad\", version: \"1.0\" }",
    );
    env.config_file("svc-a", "config.yml", "peer: test:b\n");
    env.config_file("svc-b", "config.yml", "prefix: b\npeer: test:a\n");
    env.config_file("bad", "config.yml", "prefix: x\n");
    let mut cfg: HostConfig = env.host_config("");
    cfg.plugins.max_failures = 1_000_000;
    let (host, bridge) = start(cfg).await;
    let players = env_num("PUMBO_LOAD_PLAYERS", 100);
    let secs = env_num("PUMBO_LOAD_SECS", 5);
    for i in 1..=players {
        host.player_joined(player(i, &format!("p{i}"), Some("lobby")));
    }
    let baseline = tokio::runtime::Handle::current()
        .metrics()
        .num_alive_tasks();
    let hangs = Arc::new(AtomicU64::new(0));
    let rounds = Arc::new(AtomicU64::new(0));
    let until = Instant::now() + Duration::from_secs(secs);
    let mut tasks = Vec::new();
    for i in 1..=players {
        let (host, hangs, rounds) = (host.clone(), hangs.clone(), rounds.clone());
        tasks.push(tokio::spawn(async move {
            let mut n = 0u64;
            while Instant::now() < until {
                let e = ConnectEvent {
                    player: i,
                    target: "loop".into(),
                    reason: "test".into(),
                };
                if tokio::time::timeout(Duration::from_secs(10), host.on_server_connect(e))
                    .await
                    .is_err()
                {
                    hangs.fetch_add(1, Ordering::Relaxed);
                }
                let line = match n % 4 {
                    0 => format!("/call test:b ping {}", 1 + n % 12),
                    1 => format!("/reg c{}", i % 10),
                    2 if i % 50 == 0 => "/call test:bad hang 0".to_string(),
                    3 if i % 97 == 0 && n % 40 == 3 => "/call test:bad spin 0".to_string(),
                    _ => "/echo x".to_string(),
                };
                let _ = host.dispatch_command(CommandSender::Player(i), &line);
                if tokio::time::timeout(Duration::from_secs(10), host.on_chat(i, "echo:2".into()))
                    .await
                    .is_err()
                {
                    hangs.fetch_add(1, Ordering::Relaxed);
                }
                n += 1;
                rounds.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let calls = bridge.count(|c| matches!(c, pumbo_host::PlayerCommand::Message(m) if m.plain_text().starts_with("call ")));
    eprintln!(
        "[measure] load: {players} players, {secs} s, {} rounds, {calls} service answers, hangs {}",
        rounds.load(Ordering::Relaxed),
        hangs.load(Ordering::Relaxed)
    );
    assert_eq!(hangs.load(Ordering::Relaxed), 0);
    // Calls still in flight (hang, slow) end within the service deadline.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mut alive = 0;
    for _ in 0..300 {
        alive = tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks();
        if alive <= baseline + 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!("[measure] tasks after the load: {alive} (baseline {baseline})");
    // The hanging provider keeps its own tasks (they cannot be cancelled in
    // wasmtime 49); host tasks must not leak beyond them.
    assert!(
        alive <= baseline + 8,
        "tasks leaked: {alive}, baseline {baseline}"
    );
    assert_eq!(host.plugin("svc-a").unwrap().status(), Status::Running);
    assert_eq!(
        ask(&host, &bridge, 1, "/call test:b ping 3", "call").await,
        "call ok 3"
    );
}

/// `file` and `export` of `pumbo:permissions` hand over or read out every
/// rank, so only the host may call them; `check-offline` stays open.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_cannot_call_host_only_method() {
    let env = Env::new("host-only");
    env.plugin(
        "perm",
        "test",
        "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.config_file("perm", "config.yml", "report: 99\n");
    env.plugin(
        "evil",
        "test",
        "uses:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.config_file("evil", "config.yml", "prefix: e\n");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    host.player_joined(player(1, "a", None));
    wait_status(&host, "perm", LONG, |s| *s == Status::Running).await;
    let b = &*bridge;
    let files = || {
        b.messages(99)
            .iter()
            .filter(|m| m.starts_with("file "))
            .count()
    };
    // The host hands the provider permissions.yml at its start.
    wait_for("file from the host", LONG, || files() == 1).await;
    for method in ["file", "export"] {
        let got = ask(
            &host,
            b,
            1,
            &format!("/ecall pumbo:permissions {method} 0"),
            "call",
        )
        .await;
        assert!(got.contains("notdeclared"), "{method}: {got}");
    }
    // The open method reaches the provider (which rejects the test payload).
    let got = ask(
        &host,
        b,
        1,
        "/ecall pumbo:permissions check-offline 0",
        "call",
    )
    .await;
    assert!(got.starts_with("call err rejected"), "{got}");
    assert_eq!(files(), 1);
    host.shutdown().await;
}
