//! The provider's life: restarts, file handoffs, outages, and providers that stop the start.

use super::*;

/// A provider that gives `pumbo.test.fly`; the file gives every player
/// `pumbo.test.base`, a rank the provider took away.
fn provider_env(tag: &str) -> Env {
    let env = Env::new(tag);
    env.plugin("perm", "test", PROVIDER);
    env.config_file(
        "perm",
        "config.yml",
        "report: 99\nperms:\n  - { node: pumbo.test.fly, value: true, ctx: global }\n",
    );
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base]\n",
    );
    env
}

/// Joins a player and runs the gates (where the provider loads it).
async fn login(host: &Host, id: u64, name: &str) -> GateOutcome {
    host.player_joined(player(id, name, None));
    host.run_gates(id).await
}

fn on_provider_set(host: &Host, id: u64) -> bool {
    host.has_permission(id, "pumbo.test.fly", None)
        && !host.has_permission(id, "pumbo.test.base", None)
}

/// Waits until the provider's set reaches the player: on a slow machine the
/// provider may still be starting at the login, and the retry loads it later.
async fn until_provider_set(host: &Host, id: u64) {
    for _ in 0..400 {
        if on_provider_set(host, id) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the provider's set never reached player {id}");
}

/// A restart that fails to load the players again keeps their last set from
/// the provider; the file does not give back what the provider took away.
#[tokio::test(flavor = "multi_thread")]
async fn provider_restart_keeps_last_sets() {
    let env = provider_env("provider-restart");
    let (host, bridge) = start(env.host_config(PERM)).await;
    assert_eq!(login(&host, 1, "steve").await, GateOutcome::Pass);
    assert!(on_provider_set(&host, 1));
    env.config_file("perm", "config.yml", "report: 99\nfail_load: true\n");
    bridge.clear();
    host.reload_plugin("perm").await.unwrap();
    wait_for("the load after the restart", LONG, || {
        bridge.count(|c| matches!(c, pumbo_host::PlayerCommand::Message(m) if m.plain_text() == "load steve")) > 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(on_provider_set(&host, 1));
    host.shutdown().await;
}

/// `/prox reload` hands a changed `permissions.yml` to the running provider
/// (PumboPerms compares its import with it); the same file is not sent again.
#[tokio::test(flavor = "multi_thread")]
async fn reload_hands_a_changed_file_to_the_provider() {
    let env = provider_env("provider-file-reload");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let files = || -> Vec<String> {
        let all = bridge.messages(99).into_iter();
        all.filter(|m| m.starts_with("file ")).collect()
    };
    wait_for("the file at the start", LONG, || files().len() == 1).await;
    host.reload_permissions().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(files().len(), 1, "an unchanged file is not sent");

    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, pumbo.test.more]\n",
    );
    host.reload_permissions().unwrap();
    wait_for("the changed file", LONG, || files().len() == 2).await;
    let sent = files();
    assert_ne!(sent[0], sent[1], "the new file: {sent:?}");
    host.reload_permissions().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(files().len(), 2, "the same file again is not sent");
    host.shutdown().await;
}

/// A file the provider did not take is handed again by the next `/prox
/// reload`, though the file did not change in between.
#[tokio::test(flavor = "multi_thread")]
async fn failed_handoff_is_retried_by_the_next_reload() {
    let env = provider_env("provider-file-retry");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let files = || -> Vec<String> {
        let all = bridge.messages(99).into_iter();
        all.filter(|m| m.starts_with("file ")).collect()
    };
    wait_for("the file at the start", LONG, || files().len() == 1).await;
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, pumbo.test.refuse]\n",
    );
    host.reload_permissions().unwrap();
    let refused = || bridge.messages(99).contains(&"refused file".to_string());
    wait_for("the refused file", LONG, refused).await;
    host.reload_permissions().unwrap();
    wait_for("the same file again", LONG, || files().len() == 2).await;
    host.shutdown().await;
}

/// A file read before a newer `/prox reload` can reach the provider after
/// the newer one; the provider still ends with the newest file.
#[tokio::test(flavor = "multi_thread")]
async fn provider_ends_with_the_newest_file() {
    let env = provider_env("provider-file-newest");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let files = || -> Vec<String> {
        let all = bridge.messages(99).into_iter();
        all.filter(|m| m.starts_with("file ")).collect()
    };
    wait_for("the file at the start", LONG, || files().len() == 1).await;
    let path = env.root.join("permissions.yml");
    let original = std::fs::read_to_string(&path).unwrap();
    // The provider takes 500 ms over this file.
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, pumbo.test.slowfile]\n",
    );
    host.reload_permissions().unwrap();
    let slow = || bridge.messages(99).contains(&"slow file".to_string());
    wait_for("the slow file", LONG, slow).await;
    // The edit is undone while the provider still reads it.
    std::fs::write(&path, original).unwrap();
    host.reload_permissions().unwrap();
    wait_for("the slow file to land", LONG, || files().len() >= 3).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let sent = files();
    assert_eq!(
        sent.last(),
        sent.first(),
        "the newest file goes last: {sent:?}"
    );
    host.shutdown().await;
}

/// A file that timed out can still reach the provider, so after a timeout
/// the host takes no file as accepted and an undone edit is handed again.
#[tokio::test(flavor = "multi_thread")]
async fn provider_ends_with_the_newest_file_after_a_timeout() {
    let env = provider_env("provider-file-timeout");
    // Calls end after 200 ms, the slow file lands after 500 ms.
    env.plugin(
        "perm",
        "test",
        "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\", max-timeout-ms: 200 }",
    );
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let files = || -> Vec<String> {
        let all = bridge.messages(99).into_iter();
        all.filter(|m| m.starts_with("file ")).collect()
    };
    wait_for("the file at the start", LONG, || files().len() == 1).await;
    let path = env.root.join("permissions.yml");
    let original = std::fs::read_to_string(&path).unwrap();
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, pumbo.test.slowfile]\n",
    );
    host.reload_permissions().unwrap();
    wait_for("the late slow file", LONG, || files().len() == 2).await;
    std::fs::write(&path, original).unwrap();
    host.reload_permissions().unwrap();
    wait_for("the undone edit", LONG, || files().len() == 3).await;
    let sent = files();
    assert_eq!(sent.last(), sent.first(), "{sent:?}");
    host.shutdown().await;
}

/// An unloaded provider: players online keep its set, new logins are refused
/// (`on-load-failure: deny`, the default).
#[tokio::test(flavor = "multi_thread")]
async fn disabled_provider_denies_new_logins_keeps_online() {
    logs();
    let env = provider_env("provider-disabled");
    let (host, _) = start(env.host_config(PERM)).await;
    assert_eq!(login(&host, 1, "steve").await, GateOutcome::Pass);
    host.plugin("perm").unwrap().unload().await.unwrap();
    assert!(on_provider_set(&host, 1));
    let GateOutcome::Deny(t) = login(&host, 2, "alex").await else {
        panic!("a new login passed without the provider");
    };
    assert!(
        t.plain_text()
            .contains("Permissions are temporarily unavailable")
    );
    let log = logs();
    assert!(
        log.contains("/prox plugins reload perm") && log.contains("new logins are refused"),
        "{log}"
    );
    host.shutdown().await;
}

/// A reload or the shutdown of the provider is not an outage: only an
/// unload (or a disabled provider) logs that it is down.
#[tokio::test(flavor = "multi_thread")]
async fn provider_down_warning_only_when_it_is_down() {
    logs();
    let env = Env::new("provider-down-warning");
    env.plugin("perm-alarm", "test", PROVIDER);
    let (host, _) = start(env.host_config("permissions: { provider: perm-alarm }\n")).await;
    let down = || {
        logs()
            .matches("permission provider perm-alarm is down")
            .count()
    };
    host.reload_plugin("perm-alarm").await.unwrap();
    wait_status(&host, "perm-alarm", LONG, |s| *s == Status::Running).await;
    assert_eq!(down(), 0, "reload");
    host.plugin("perm-alarm").unwrap().unload().await.unwrap();
    wait_for("the warning", LONG, || down() == 1).await;
    host.reload_plugin("perm-alarm").await.unwrap();
    host.shutdown().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(down(), 1, "shutdown");
}

/// With `on-load-failure: file-only` a new login gets permissions.yml while
/// the provider is down; players online keep the provider's set.
#[tokio::test(flavor = "multi_thread")]
async fn file_only_lets_new_logins_in_on_file() {
    let env = provider_env("provider-file-only");
    let cfg = env.host_config("permissions: { provider: perm, on-load-failure: file-only }\n");
    let (host, _) = start(cfg).await;
    assert_eq!(login(&host, 1, "steve").await, GateOutcome::Pass);
    host.plugin("perm").unwrap().unload().await.unwrap();
    assert_eq!(login(&host, 2, "alex").await, GateOutcome::Pass);
    assert!(host.has_permission(2, "pumbo.test.base", None));
    assert!(!host.has_permission(2, "pumbo.test.fly", None));
    assert!(on_provider_set(&host, 1));
    host.shutdown().await;
}

/// The export for backends stays `proxy-rules` while the provider is
/// unloaded: backends never fall back to their own data.
#[tokio::test(flavor = "multi_thread")]
async fn export_keeps_proxy_rules_when_the_provider_is_disabled() {
    let env = provider_env("export-disabled");
    let (host, _) = start(env.host_config(PERM)).await;
    host.plugin("perm").unwrap().unload().await.unwrap();
    let text = host.permissions_export("survival").await;
    let x: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(x["proxy-rules"], serde_json::json!(true), "{text}");
    assert_eq!(x["users"], serde_json::json!([]), "{text}");
    assert!(text.len() < 1024, "{text}");
    host.shutdown().await;
}

/// A set the provider pushes while a load of the same player runs is newer
/// than the load's answer.
#[tokio::test(flavor = "multi_thread")]
async fn older_load_does_not_overwrite_replace() {
    let env = provider_env("older-load");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    host.player_joined(player(1, "slowload_steve", None));
    let gates = {
        let host = host.clone();
        tokio::spawn(async move { host.run_gates(1).await })
    };
    // The load takes 500 ms after its report; meanwhile the provider replaces the set.
    wait_for("the load of slowload_steve", LONG, || {
        bridge
            .messages(99)
            .iter()
            .any(|m| m == "load slowload_steve")
    })
    .await;
    let repl = ask(&host, &bridge, 1, "/prepl", "prepl").await;
    assert_eq!(repl, "prepl Some(Ok(()))");
    assert_eq!(gates.await.unwrap(), GateOutcome::Pass);
    assert!(!host.has_permission(1, "pumbo.test.fly", None));
    assert!(!host.has_permission(1, "pumbo.test.base", None));
    host.shutdown().await;
}

/// A player the provider failed to load is loaded again by the host while
/// the provider runs (every 5 s).
#[tokio::test(flavor = "multi_thread")]
async fn eligible_unloaded_players_are_retried() {
    let env = provider_env("retry-unloaded");
    let cfg = env.host_config("permissions: { provider: perm, on-load-failure: file-only }\n");
    let (host, _) = start(cfg).await;
    assert_eq!(login(&host, 1, "flaky_steve").await, GateOutcome::Pass);
    assert!(
        host.has_permission(1, "pumbo.test.base", None),
        "on the file first"
    );
    wait_for("the retry", Duration::from_secs(15), || {
        on_provider_set(&host, 1)
    })
    .await;
    host.shutdown().await;
}

/// The test plugin with a manifest built in (a custom section appended to
/// the module), like a release file.
fn with_manifest(wasm: &[u8], manifest: &str) -> Vec<u8> {
    fn leb(out: &mut Vec<u8>, mut n: usize) {
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            out.push(if n == 0 { b } else { b | 0x80 });
            if n == 0 {
                return;
            }
        }
    }
    let name = pumbo_host::manifest::MANIFEST_SECTION.as_bytes();
    let mut section = Vec::new();
    leb(&mut section, name.len());
    section.extend_from_slice(name);
    section.extend_from_slice(manifest.as_bytes());
    let mut out = wasm.to_vec();
    out.push(0);
    leb(&mut out, section.len());
    out.extend(section);
    out
}

/// Two files of the permission provider (an update next to the old file):
/// the proxy does not start, so the network never runs on permissions.yml.
#[tokio::test(flavor = "multi_thread")]
async fn duplicate_provider_id_stops_start() {
    let env = Env::new("duplicate-provider");
    let manifest = format!("id: pumbo-perms\nversion: 0.1.0\napi: \"0.1\"\n{PROVIDER}\n");
    let file = with_manifest(&std::fs::read(wasm("test")).unwrap(), &manifest);
    std::fs::write(env.plugins().join("PumboPerms-old.wasm"), &file).unwrap();
    std::fs::write(env.plugins().join("PumboPerms-new.wasm"), &file).unwrap();
    let err = Host::start(env.host_config(""), Arc::new(FakeBridge::default()))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("PumboPerms-new.wasm")
            && err.contains("PumboPerms-old.wasm")
            && err.contains("delete the older one"),
        "{err}"
    );
    // Another plugin in two files is skipped as before.
    let cfg = env.host_config("permissions: { provider: file }\n");
    let (host, _) = start(cfg).await;
    assert!(host.plugin("pumbo-perms").is_none());
    host.shutdown().await;
}

/// A provider named in `permissions.provider`, or pumbo-perms under `auto`,
/// that does not load (a build for another plugin API) stops the start
/// instead of handing over to the file.
#[tokio::test(flavor = "multi_thread")]
async fn named_provider_that_fails_to_load_stops_start() {
    let env = Env::new("broken-provider");
    let manifest = format!("id: perm\nversion: 0.1.0\napi: \"0.0\"\n{PROVIDER}\n");
    let file = with_manifest(&std::fs::read(wasm("test")).unwrap(), &manifest);
    std::fs::write(env.plugins().join("PumboPerms.wasm"), &file).unwrap();
    let cfg = env.host_config("permissions: { provider: perm }\n");
    let err = Host::start(cfg, Arc::new(FakeBridge::default()))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("did not load")
            && err.contains("PumboPerms.wasm")
            && err.contains("or set permissions.provider: file to run on"),
        "{err}"
    );
    // `provider: file` is the way out.
    let (host, _) = start(env.host_config("permissions: { provider: file }\n")).await;
    assert!(host.plugin("perm").is_none());
    host.shutdown().await;
    std::fs::remove_file(env.plugins().join("PumboPerms.wasm")).unwrap();
    let manifest = format!("id: pumbo-perms\nversion: 0.1.0\napi: \"0.0\"\n{PROVIDER}\n");
    let file = with_manifest(&std::fs::read(wasm("test")).unwrap(), &manifest);
    std::fs::write(env.plugins().join("PumboPerms-new.wasm"), &file).unwrap();
    let err = Host::start(env.host_config(""), Arc::new(FakeBridge::default()))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("did not load")
            && err.contains("PumboPerms-new.wasm")
            && err.contains("or set permissions.provider: file to run on"),
        "{err}"
    );
}

/// A PumboPerms file whose manifest does not read (a broken download, a
/// bad `pumbo-perms.yml`) is known by its name: under `auto` and when named
/// it stops the start, and the error says how to run on the file instead.
#[tokio::test(flavor = "multi_thread")]
async fn provider_without_a_readable_manifest_stops_start() {
    let env = Env::new("unreadable-provider");
    let fails = async |extra: &str| {
        Host::start(env.host_config(extra), Arc::new(FakeBridge::default()))
            .await
            .unwrap_err()
            .to_string()
    };
    let garbage: Vec<u8> = (0..2000u32).map(|i| (i * 7919 % 251) as u8).collect();
    for file in ["pumbo-perms.wasm", "PumboPerms.wasm"] {
        std::fs::write(env.plugins().join(file), &garbage).unwrap();
        for extra in ["", "permissions: { provider: pumbo-perms }\n"] {
            let err = fails(extra).await;
            assert!(
                err.contains("did not load")
                    && err.contains(file)
                    && err.contains("or set permissions.provider: file"),
                "{file} {extra}: {err}"
            );
        }
        std::fs::remove_file(env.plugins().join(file)).unwrap();
    }
    let manifest = format!("id: pumbo-perms\nversion: 0.1.0\napi: \"0.1\"\n{PROVIDER}\n");
    let file = with_manifest(&std::fs::read(wasm("test")).unwrap(), &manifest);
    std::fs::write(env.plugins().join("pumbo-perms.wasm"), &file).unwrap();
    std::fs::write(env.plugins().join("pumbo-perms.yml"), "id: [pumbo-perms\n").unwrap();
    let err = fails("").await;
    assert!(
        err.contains("did not load") && err.contains("pumbo-perms.yml"),
        "{err}"
    );
}

/// A player who logs in while the provider is still starting (it takes
/// 500 ms to accept this file) is loaded once: the start loads again only
/// the players it found when the provider started.
#[tokio::test(flavor = "multi_thread")]
async fn login_during_provider_start_loads_once() {
    let env = provider_env("load-once");
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, pumbo.test.slowfile]\n",
    );
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    assert_eq!(login(&host, 7, "steve").await, GateOutcome::Pass);
    until_provider_set(&host, 7).await;
    // Past the slow file and the loads the provider's start makes after it.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let messages = bridge.messages(99);
    let loads = messages.iter().filter(|m| *m == "load steve").count();
    assert_eq!(loads, 1, "{messages:?}");
    host.shutdown().await;
}

/// A set the provider pushes for a player drops the cached `has-offline`
/// answers about that player.
#[tokio::test(flavor = "multi_thread")]
async fn offline_cache_cleared_on_replace() {
    let env = provider_env("offline-cache");
    env.plugin("asker", "test", "");
    env.config_file("asker", "config.yml", "prefix: q\n");
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    // Its UUID has the same high and low half, as `/qhasoff` builds them.
    let id = 0xabcd;
    assert_eq!(login(&host, id, "steve").await, GateOutcome::Pass);
    // A load of the player clears its cached answers, so it must be done first.
    until_provider_set(&host, id).await;
    let asked = |b: &FakeBridge| {
        b.messages(99)
            .iter()
            .filter(|m| m.starts_with("offline "))
            .count()
    };
    let line = format!("/qhasoff {id} pumbo.test.fly");
    assert_eq!(
        ask(&host, &bridge, id, &line, "hasoff").await,
        "hasoff Ok(true)"
    );
    assert_eq!(
        ask(&host, &bridge, id, &line, "hasoff").await,
        "hasoff Ok(true)"
    );
    assert_eq!(asked(&bridge), 1, "the second answer is cached");
    assert_eq!(
        ask(&host, &bridge, id, "/prepl", "prepl").await,
        "prepl Some(Ok(()))"
    );
    ask(&host, &bridge, id, &line, "hasoff").await;
    assert_eq!(asked(&bridge), 2, "asked again after the push");
    host.shutdown().await;
}

/// PumboPerms on the proxy (`PUMBO_PERMS_WASM`: a built `pumbo-perms.wasm`,
/// run with `--ignored`) imports `permissions.yml` with 3000
/// players in 20 groups of 50 nodes, then takes a change in `default`, which
/// every group inherits, with 200 of them online. Neither trips the time
/// budget, also with `memory-mb: 64`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PUMBO_PERMS_WASM, a built pumbo-perms.wasm"]
async fn provider_change_fits_wasm_budget() {
    let wasm = std::env::var("PUMBO_PERMS_WASM").expect("PUMBO_PERMS_WASM");
    logs();
    let mut yml = String::from("groups:\n  default: {}\n");
    for g in 0..20 {
        let nodes: Vec<String> = (0..50).map(|n| format!("budget.g{g}.n{n}")).collect();
        yml.push_str(&format!(
            "  g{g}: {{ inherits: [default], permissions: [{}] }}\n",
            nodes.join(", ")
        ));
    }
    yml.push_str("players:\n");
    for id in 1..=3000u64 {
        let uuid = uuid::Uuid::from_u64_pair(0xabcd, id);
        yml.push_str(&format!("  {uuid}: {{ groups: [g{}] }}\n", id % 20));
    }
    for memory in [None, Some(64)] {
        let env = Env::new("perms-budget");
        std::fs::copy(&wasm, env.plugins().join("pumbo-perms.wasm")).unwrap();
        env.file("permissions.yml", &yml);
        let mut cfg = env.host_config("");
        if let Some(mb) = memory {
            cfg.plugins.memory_mb = mb;
        }
        let from = logs().len();
        let (host, _) = start(cfg).await;
        let t = Instant::now();
        wait_for("the import of permissions.yml", LONG, || {
            logs()
                .get(from..)
                .is_some_and(|l| l.contains("permissions.yml: "))
        })
        .await;
        let import = t.elapsed();
        let slot = host.plugin("pumbo-perms").unwrap();
        let generation = slot.generation.load(Ordering::SeqCst);
        for id in 1..=200 {
            assert_eq!(login(&host, id, &format!("p{id}")).await, GateOutcome::Pass);
        }
        wait_for("the sets of the provider", LONG, || {
            (1..=200).all(|id| host.has_permission(id, &format!("budget.g{}.n0", id % 20), None))
        })
        .await;
        let t = Instant::now();
        assert_eq!(
            host.dispatch_command(
                CommandSender::Console,
                "/pp group default permission set budget.all true"
            ),
            CommandOutcome::Handled
        );
        wait_for("the change for every player", LONG, || {
            (1..=200).all(|id| host.has_permission(id, "budget.all", None))
        })
        .await;
        let change = t.elapsed();
        eprintln!(
            "[measure] memory-mb {memory:?}: import of 3000 players after the start {import:?}, change for 200 players {change:?}"
        );
        assert_eq!(slot.status(), Status::Running);
        assert_eq!(
            slot.generation.load(Ordering::SeqCst),
            generation,
            "the instance restarted"
        );
        let log = logs();
        let trap = log
            .get(from..)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("pumbo-perms"))
            .find(|l| l.contains("budget exceeded") || l.contains("plugin failed"));
        assert!(trap.is_none(), "{trap:?}");
        host.shutdown().await;
    }
}
