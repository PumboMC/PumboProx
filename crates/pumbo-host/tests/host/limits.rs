//! Limits on a plugin: host call loops, time budgets, memory and input floods.

use super::*;

/// Plan §4.4 item 9: `on-server-connect` calls `connect` (leading to another
/// `on-server-connect` of the same plugin), `on-command` registers commands,
/// `on-chat` sends chat back to the player (fed in as chat again), for many
/// players at once. Zero hangs, no leaked tasks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reentrancy_under_load() {
    let env = Env::new("reentrancy");
    env.plugin("loop", "test", r#"events: [server-connect, chat]"#);
    let mut cfg = env.host_config("");
    // A loaded CI machine can miss the default deadlines (chat 200 ms, connect 2 s); a
    // missed deadline lets the event through, which is not what this test is about.
    cfg.plugins.timeouts.insert(EventKind::ServerConnect, 8_000);
    cfg.plugins.timeouts.insert(EventKind::Chat, 8_000);
    let (host, bridge) = start(cfg).await;
    assert_eq!(host.plugin("loop").unwrap().status(), Status::Running);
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
            while Instant::now() < until {
                let e = ConnectEvent {
                    player: i,
                    target: "loop".into(),
                    reason: "test".into(),
                };
                match tokio::time::timeout(Duration::from_secs(10), host.on_server_connect(e)).await
                {
                    Ok(ConnectDecision::Deny(t)) => assert_eq!(t.plain_text(), "moved to lobby"),
                    Ok(other) => panic!("unexpected {other:?}"),
                    Err(_) => {
                        hangs.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let out =
                    host.dispatch_command(CommandSender::Player(i), &format!("/reg c{}", i % 20));
                assert_eq!(out, CommandOutcome::Handled);
                match tokio::time::timeout(
                    Duration::from_secs(10),
                    host.on_chat(i, "echo:3".into()),
                )
                .await
                {
                    Ok(r) => assert_eq!(r, ChatReply::Cancel),
                    Err(_) => {
                        hangs.fetch_add(1, Ordering::Relaxed);
                    }
                }
                rounds.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let rounds = rounds.load(Ordering::Relaxed);
    eprintln!(
        "[measure] {players} players, {secs} s: {rounds} rounds ({} connects through the plugin)",
        bridge.connects.load(Ordering::Relaxed)
    );
    assert_eq!(hangs.load(Ordering::Relaxed), 0, "hangs");
    assert!(rounds > players);
    // Echo chains end by themselves; then the task count is back to the baseline.
    let mut alive = 0;
    for _ in 0..200 {
        alive = tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks();
        if alive <= baseline + 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        alive <= baseline + 2,
        "tasks leaked: {alive} alive, baseline {baseline}"
    );
    assert_eq!(host.on_chat(1, "hello".into()).await, ChatReply::Pass);
    assert_eq!(host.plugin("loop").unwrap().status(), Status::Running);
}

/// An endless loop is stopped by the time budget, the plugin restarts and
/// the host and other plugins keep answering.
#[tokio::test(flavor = "multi_thread")]
async fn endless_loop_is_interrupted() {
    // A loop that is never stopped hangs the call: the watchdog ends the test.
    let _watchdog = Watchdog::new("endless_loop_is_interrupted", Duration::from_secs(90));
    let env = Env::new("spin");
    env.plugin("spin", "test", r#"events: [chat]"#);
    env.plugin("other", "test", r#"events: [chat]"#);
    env.config_file("other", "config.yml", "prefix: o\n");
    let (host, bridge) = start(env.host_config("")).await;
    assert_eq!(host.plugin("other").unwrap().status(), Status::Running);
    host.player_joined(player(1, "a", Some("lobby")));
    let started = Instant::now();
    assert_eq!(
        fail_by(&host, "spin", CommandSender::Player(1), "/spin").await,
        CommandOutcome::Handled
    );
    let trapped = started.elapsed();
    eprintln!("[measure] endless loop stopped after {trapped:?}");
    // The other plugin works during the restart.
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/oecho hi"),
        CommandOutcome::Handled
    );
    wait_for("echo of the other plugin", LONG, || {
        bridge.messages(1).contains(&"echo hi".to_string())
    })
    .await;
    wait_status(&host, "spin", LONG, |s| *s == Status::Running).await;
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/echo back"),
        CommandOutcome::Handled
    );
    wait_for("echo after restart", LONG, || {
        bridge.messages(1).contains(&"echo back".to_string())
    })
    .await;
}

/// A loop that calls the host all the time (every import returns at once) is
/// stopped too: the imports do not reset the limit of continuous work, and
/// neither do events of the same plugin that arrive meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_call_loop_is_stopped() {
    // The limit counts the ticks in which the plugin ran, not wall time: on a
    // loaded machine the loop lives longer, so only a hang fails this test.
    let _watchdog = Watchdog::new("host_call_loop_is_stopped", Duration::from_secs(300));
    let env = Env::new("hostloop");
    env.plugin("hot", "test", r#"events: [chat]"#);
    env.plugin("other", "test", r#"events: [chat]"#);
    env.config_file("other", "config.yml", "prefix: o\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", Some("lobby")));
    let slot = host.plugin("hot").unwrap();
    let instance = slot.generation.load(Ordering::SeqCst);
    let started = Instant::now();
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/hostloop"),
        CommandOutcome::Handled
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The other plugin answers while the loop runs.
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/oecho hi"),
        CommandOutcome::Handled
    );
    wait_for("echo of the other plugin", LONG, || {
        bridge.messages(1).contains(&"echo hi".to_string())
    })
    .await;
    assert!(
        slot.status() == Status::Running && slot.generation.load(Ordering::SeqCst) == instance,
        "the echo came only after the loop was stopped"
    );
    while slot.status() == Status::Running && slot.generation.load(Ordering::SeqCst) == instance {
        assert!(started.elapsed() < LONG, "the loop still runs");
        let _ = host.dispatch_command(CommandSender::Player(1), "/echo x");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eprintln!(
        "[measure] loop with host calls stopped after {:?}",
        started.elapsed()
    );
    wait_status(&host, "hot", LONG, |s| *s == Status::Running).await;
}

/// While a plugin loops on host calls, the worker is given back every epoch
/// tick: `/prox plugins reload` gets through long before the loop is stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reload_gets_through_host_call_loop() {
    let _watchdog = Watchdog::new(
        "reload_gets_through_host_call_loop",
        Duration::from_secs(90),
    );
    let env = Env::new("hostloopreload");
    env.plugin("hot", "test", r#"events: [chat]"#);
    let mut cfg = env.host_config("");
    // Continuous work is stopped after 5 × 4 s here, so the reload is not the
    // restart after a trap.
    cfg.plugins.budget_ms = 4_000;
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", Some("lobby")));
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/hostloop"),
        CommandOutcome::Handled
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = Instant::now();
    let r = tokio::time::timeout(Duration::from_secs(15), host.reload_plugin("hot")).await;
    eprintln!(
        "[measure] reload during a loop took {:?}",
        started.elapsed()
    );
    assert_eq!(r, Ok(Ok(())));
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/echo back"),
        CommandOutcome::Handled
    );
    wait_for("echo after reload", LONG, || {
        bridge.messages(1).contains(&"echo back".to_string())
    })
    .await;
}

/// `init` that loops on host calls is ended by `init-timeout-ms`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn init_host_call_loop_times_out() {
    let _watchdog = Watchdog::new("init_host_call_loop_times_out", Duration::from_secs(90));
    let env = Env::new("hostloopinit");
    env.plugin("hot", "test", r#"events: [chat]"#);
    env.config_file("hot", "config.yml", "hostloop_init: true\n");
    let mut cfg = env.host_config("");
    cfg.plugins.init_timeout_ms = 1_000;
    let (host, _) = start(cfg).await;
    let s = wait_status(&host, "hot", Duration::from_secs(30), |s| {
        matches!(s, Status::InitFailed(_) | Status::Disabled(_))
    })
    .await;
    assert!(format!("{s:?}").contains("init timed out"), "{s:?}");
}

/// Loading has its own budget: `init` that works 600 ms without calling the
/// host loads (`load-budget-ms`, 2 s), work in a command is stopped
/// (`budget-ms`, 200 ms), and the restart after it loads again. The budgets
/// count the time the plugin ran, not wall time, so the command works far
/// longer than its budget: a loaded machine runs it for a fraction of that.
#[tokio::test(flavor = "multi_thread")]
async fn loading_has_its_own_budget() {
    let env = Env::new("loadbudget");
    env.plugin("busy", "test", r#"events: [chat]"#);
    env.config_file("busy", "config.yml", "busy_init_ms: 600\n");
    let (host, _) = start(env.host_config("")).await;
    let slot = host.plugin("busy").unwrap();
    assert_eq!(slot.status(), Status::Running);
    host.player_joined(player(1, "a", Some("lobby")));
    assert_eq!(
        fail_by(&host, "busy", CommandSender::Player(1), "/busy 60000").await,
        CommandOutcome::Handled
    );
    wait_for("restart of busy", LONG, || slot.status() == Status::Running).await;
}

/// Memory limit: an allocation above the limit traps, the plugin restarts.
#[tokio::test(flavor = "multi_thread")]
async fn memory_limit() {
    let env = Env::new("memory");
    env.plugin("mem", "test", "");
    let mut cfg = env.host_config("");
    cfg.plugins.memory_mb = 32;
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", None));
    assert_eq!(
        fail_by(&host, "mem", CommandSender::Player(1), "/alloc 64").await,
        CommandOutcome::Handled
    );
    wait_status(&host, "mem", LONG, |s| *s == Status::Running).await;
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/alloc 4"),
        CommandOutcome::Handled
    );
    wait_for("small allocation", LONG, || {
        bridge.messages(1).contains(&"alloc 4194304".to_string())
    })
    .await;
}

/// Bots in a virtual world flood the plugin with 32 KB plugin messages
/// (GAP3-01): the batches stay small enough for a plugin with 48 MB of
/// memory, the `/release` typed after the flood still arrives, and the
/// dropped inputs show in the metrics.
#[tokio::test(flavor = "multi_thread")]
async fn virtual_input_flood_is_bounded() {
    let env = Env::new("inputflood");
    env.plugin(
        "vw",
        "test",
        "events: [gate, virtual-input]\ngate: { name: vw, priority: 100 }",
    );
    let mut cfg = env.host_config("");
    cfg.plugins.memory_mb = 48;
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "virtual_a", None));
    let h = host.clone();
    let gate = tokio::spawn(async move { h.run_gates(1).await });
    let mut inputs = None;
    wait_for("the virtual world", LONG, || {
        inputs = bridge
            .sent
            .lock()
            .unwrap()
            .iter()
            .find_map(|(p, c)| match c {
                pumbo_host::bridge::PlayerCommand::Virtual(pumbo_virtual::Command::Enter {
                    inputs,
                    ..
                }) if *p == 1 => Some(inputs.clone()),
                _ => None,
            });
        inputs.is_some()
    })
    .await;
    let inputs = inputs.unwrap();
    let send = |input| {
        let inputs = inputs.clone();
        async move {
            inputs
                .send(pumbo_virtual::PlayerInput { player: 1, input })
                .await
                .unwrap();
        }
    };
    for _ in 0..6000 {
        send(pumbo_virtual::Input::PluginMessage(
            "bot:spam".into(),
            vec![7; 32 * 1024],
        ))
        .await;
    }
    send(pumbo_virtual::Input::Command("release".into())).await;
    let r = tokio::time::timeout(LONG, gate).await.unwrap().unwrap();
    assert_eq!(r, GateOutcome::Pass);
    assert_eq!(host.plugin("vw").unwrap().status(), Status::Running);
    let metrics = host.render_metrics();
    let dropped: u64 = metrics
        .lines()
        .find_map(|l| l.strip_prefix("pumbo_virtual_inputs_dropped_total{plugin=\"vw\"} "))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    eprintln!("[measure] flood of 6000 plugin messages: {dropped} dropped");
    assert!(dropped > 0, "{metrics}");
}

/// Compiling a plugin does not stop the thread that runs player sessions: on
/// a runtime with one thread, another task keeps ticking during the start,
/// which compiling takes most of.
#[tokio::test(flavor = "current_thread")]
async fn compiling_leaves_sessions_running() {
    let env = Env::new("compilefree");
    env.plugin("one", "test", r#"events: [chat]"#);
    let longest = Arc::new(AtomicU64::new(0));
    let ticker = tokio::spawn({
        let longest = longest.clone();
        async move {
            let mut last = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(1)).await;
                let gap = u64::try_from(last.elapsed().as_millis()).unwrap_or(u64::MAX);
                longest.fetch_max(gap, Ordering::Relaxed);
                last = Instant::now();
            }
        }
    });
    let t = Instant::now();
    let (host, _) = start(env.host_config("")).await;
    let took = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
    ticker.abort();
    let longest = longest.load(Ordering::Relaxed);
    eprintln!("[measure] plugin start {took} ms, longest stall {longest} ms");
    assert_eq!(host.plugin("one").unwrap().status(), Status::Running);
    assert!(
        longest * 3 < took,
        "the runtime stalled for {longest} of {took} ms"
    );
}
