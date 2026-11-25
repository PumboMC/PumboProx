//! Permission sets and exports from the plugin host, the full queue and the test plugin.

use super::*;

// ------------------------------------------------------------ permissions

const STEVE: Uuid = Uuid::from_u128(0x5e7e);

/// A folder with `permissions.yml` (Steve may change his game mode) and a
/// plugin folder, with the test plugin of pumbo-host as the permission
/// provider when `provider`; returns the config lines for them.
fn host_files(tag: &str, provider: bool) -> (PathBuf, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-bridge-host-{tag}-{}", std::process::id()));
    let plugins = dir.join("plugins");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&plugins).unwrap();
    std::fs::write(
        dir.join("permissions.yml"),
        format!("players:\n  {STEVE}:\n    permissions: [\"minecraft:command.gamemode\"]\n"),
    )
    .unwrap();
    if provider {
        std::fs::write(
            plugins.join("perm.yml"),
            "id: perm\nversion: 0.1.0\napi: \"0.1\"\npermission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }\n",
        )
        .unwrap();
        std::fs::copy(test_plugin(), plugins.join("perm.wasm")).unwrap();
    }
    let extra = format!(
        "plugins:\n  dir: {:?}\npermissions:\n  file: {:?}\n  on-load-failure: file-only\n  provider: {}\n",
        plugins.display().to_string(),
        dir.join("permissions.yml").display().to_string(),
        if provider { "perm" } else { "file" }
    );
    (dir, extra)
}

/// The test plugin of pumbo-host, built once for wasm32-wasip2.
fn test_plugin() -> PathBuf {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| wasm_plugin("pumbo-host-test-plugin"))
        .clone()
}

/// Builds the plugin `package` of the workspace for wasm32-wasip2.
fn wasm_plugin(package: &str) -> PathBuf {
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/wasm-plugins");
        let ok = std::process::Command::new(env!("CARGO"))
            .current_dir(&root)
            .args(["build", "--locked", "-p", package])
            .args([
                "--target",
                "wasm32-wasip2",
                "--profile",
                "plugin",
                "--target-dir",
            ])
            .arg(&target)
            .status()
            .unwrap()
            .success();
        assert!(ok, "cargo build of {package}");
        target.join(format!(
            "wasm32-wasip2/plugin/{}.wasm",
            package.replace('-', "_")
        ))
    }
}

/// Steve logged in to the proxy (the host knows him).
async fn steve(s: &Setup) -> pumbo_prox::server::PlayerGuard {
    let profile = GameProfile {
        id: STEVE,
        name: "Steve".into(),
        properties: Vec::new(),
    };
    let (guard, _rx) = s.proxy.register_player(&profile, s.addr).unwrap();
    let conn = pumbo_prox::plugins::connection(s.addr, "localhost", 777);
    s.proxy
        .plugins
        .get()
        .unwrap()
        .joined(profile, false, conn)
        .await
        .unwrap();
    guard
}

fn gamemode_set() -> std::collections::BTreeMap<String, bool> {
    [("minecraft:command.gamemode".to_string(), true)].into()
}

/// The bridge keeps a set that came before the player at most 30 s; a login
/// that takes longer finds none. The proxy cannot see that, so the join
/// reported by the bridge always brings the set again.
#[tokio::test]
async fn join_after_pending_expiry_resends_set() {
    let (_dir, extra) = host_files("join", false);
    let mut s = setup_with("join", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let _guard = steve(&s).await;
    s.bridge.connecting(STEVE, "lobby");
    let first = fb.perm_set().await.unwrap();
    assert_eq!(first.nodes, gamemode_set());
    fb.join(STEVE).await;
    let again = fb.perm_set().await.expect("a set on join");
    assert_eq!(again.nodes, gamemode_set());
    // A change of nothing sends nothing.
    s.bridge.perms_changed(STEVE, Some("lobby"));
    assert!(fb.perm_set().await.is_none());
}

/// A login to the backend that failed (no join, no leave), then another
/// attempt: each one sends the set, and so does the join.
#[tokio::test]
async fn reconnect_after_failed_login_resends_set() {
    let (_dir, extra) = host_files("relogin", false);
    let mut s = setup_with("relogin", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let _guard = steve(&s).await;
    s.bridge.connecting(STEVE, "lobby");
    assert_eq!(fb.perm_set().await.unwrap().nodes, gamemode_set());
    s.bridge.connecting(STEVE, "lobby");
    assert_eq!(
        fb.perm_set()
            .await
            .expect("a set for the second attempt")
            .nodes,
        gamemode_set()
    );
    fb.join(STEVE).await;
    assert!(fb.perm_set().await.is_some());
}

/// A provider that is down or does not answer leaves the info the bridge
/// has: a set sent meanwhile carries the last one.
#[tokio::test(flavor = "multi_thread")]
async fn provider_down_keeps_last_info() {
    let (_dir, extra) = host_files("info-down", true);
    let mut s = setup_with("info-down", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let _guard = steve(&s).await;
    s.bridge.connecting(STEVE, "lobby");
    let info = loop {
        let set = fb.perm_set().await.expect("a set with the info");
        if set.info.is_some() {
            break set.info;
        }
    };
    assert_eq!(info.as_deref(), Some("info lobby"));
    let host = s.proxy.plugins.get().unwrap().host.clone();
    fb.alive_during(host.plugin("perm").unwrap().unload())
        .await
        .unwrap();
    s.bridge.connecting(STEVE, "lobby");
    assert_eq!(fb.perm_set().await.expect("the forced set").info, info);
    assert!(fb.perm_set().await.is_none(), "the info was dropped");
}

/// `permissions.yml` read again (`reload` without a permission provider):
/// every bridge gets the new export.
#[tokio::test]
async fn export_resent_after_file_reload() {
    let (dir, extra) = host_files("file-reload", false);
    let mut s = setup_with("file-reload", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let first = fb.export().await.unwrap();
    assert!(
        first.contains("minecraft:command.gamemode") && !first.contains("minecraft:command.kick")
    );
    std::fs::write(
        dir.join("permissions.yml"),
        format!("players:\n  {STEVE}:\n    permissions: [\"minecraft:command.kick\"]\n"),
    )
    .unwrap();
    s.proxy.reload().unwrap();
    let second = fb.export().await.expect("an export after the reload");
    assert!(second.contains("minecraft:command.kick"), "{second}");
}

/// The permission provider stops and starts: every bridge gets the export
/// again, and it stays `proxy-rules` while the provider is down.
#[tokio::test(flavor = "multi_thread")]
async fn export_resent_on_provider_state_change() {
    let (_dir, extra) = host_files("provider-state", true);
    let mut s = setup_with("provider-state", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let rules = |x: &str| {
        let v: serde_json::Value = serde_json::from_str(x).unwrap();
        v["proxy-rules"] == serde_json::json!(true)
    };
    assert!(rules(&fb.export().await.unwrap()));
    let host = s.proxy.plugins.get().unwrap().host.clone();
    fb.alive_during(host.plugin("perm").unwrap().unload())
        .await
        .unwrap();
    assert!(rules(&fb.export().await.expect("an export when it stops")));
    fb.alive_during(host.reload_plugin("perm")).await.unwrap();
    assert!(rules(
        &fb.export().await.expect("an export when it runs again")
    ));
}

/// The permission provider reloads while Steve is on lobby: the bridge stays
/// connected and gets Steve's new set, and a bridge that comes back gets it
/// with `sync`.
#[tokio::test(flavor = "multi_thread")]
async fn provider_reload_with_a_player_keeps_the_bridge() {
    let (dir, extra) = host_files("reload-player", true);
    let provider_gives = |node: &str| {
        let d = dir.join("plugins/perm");
        std::fs::create_dir_all(&d).unwrap();
        let cfg = format!("perms:\n  - {{ node: \"{node}\", value: true, ctx: global }}\n");
        std::fs::write(d.join("config.yml"), cfg).unwrap();
    };
    let only = |node: &str| std::collections::BTreeMap::from([(node.to_string(), true)]);
    provider_gives("minecraft:command.kick");
    let mut s = setup_with("reload-player", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let _guard = steve(&s).await;
    let plugins = s.proxy.plugins.get().unwrap().clone();
    s.proxy.set_server(STEVE, Some("lobby"));
    assert!(plugins.gates(STEVE).await.is_ok());
    // What the play session does when the player's permissions change.
    let signal = s.proxy.commands_signal(STEVE).unwrap();
    let (proxy, bridge) = (s.proxy.clone(), s.bridge.clone());
    tokio::spawn(async move {
        loop {
            signal.notified().await;
            bridge.perms_changed(STEVE, proxy.server_of(STEVE).as_deref());
        }
    });
    s.bridge.connecting(STEVE, "lobby");
    fb.join(STEVE).await;
    loop {
        let set = fb.perm_set().await.expect("Steve's set from the provider");
        if set.nodes == only("minecraft:command.kick") {
            break;
        }
    }

    provider_gives("minecraft:command.ban");
    fb.alive_during(plugins.host.reload_plugin("perm"))
        .await
        .unwrap();
    loop {
        let set = fb.perm_set().await.expect("the new set after the reload");
        if set.nodes == only("minecraft:command.ban") {
            break;
        }
    }
    // A ping round trip later the session is still up.
    let _ = fb.next_of(method::PERM_SET, 6000).await;
    assert_eq!(
        s.bridge.status(Some("lobby"))[0].state,
        api::State::Connected
    );

    drop(fb);
    while s.lobby.try_recv().is_ok() {}
    let mut back = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    back.pair(&mut s.lobby).await;
    let set = back.perm_set().await.expect("Steve's set with sync");
    assert_eq!(set.nodes, only("minecraft:command.ban"));
}

/// Fills the proxy's queue to the bridge, which reads nothing: commands go
/// out until the writes block and the queue is full (a call is `busy`).
async fn fill_queue(s: &Setup) {
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for _ in 0..200 {
        for _ in 0..100 {
            let (b, busy) = (s.bridge.clone(), busy.clone());
            tokio::spawn(async move {
                let r = call(&b, "pumbo-core", method::SET_GAMEMODE, &gamemode("lobby")).await;
                if rejected(&r) == err::BUSY {
                    busy.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        if busy.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
    }
    panic!("the queue to the bridge never filled");
}

/// A bridge that stops reading (its server hangs in a write) blocks the
/// proxy's write; after 10 s the session ends with the reason. Takes 10 to 15 s.
#[tokio::test]
async fn bridge_that_reads_nothing_is_closed() {
    logs();
    let mut s = setup("stuck", 60_000).await;
    let mut fb = FakeBridge::connect_small(s.addr, &s.key).await;
    assert_eq!(fb.pair(&mut s.lobby).await, "lobby");
    fill_queue(&s).await;
    let mut lost = false;
    for _ in 0..100 {
        if s.bridge.status(Some("lobby"))[0].state == api::State::Lost {
            lost = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(lost, "the proxy closes a bridge that reads nothing");
    assert!(
        logged("bridge on lobby closed: write timed out").await,
        "{}",
        logs()
    );
}

/// A set that did not fit in the full queue does not count as sent: once the
/// bridge reads again, the next change sends the whole set.
#[tokio::test(flavor = "multi_thread")]
async fn set_dropped_by_a_full_queue_is_sent_again() {
    let (_dir, extra) = host_files("fullqueue", false);
    let mut s = setup_with("fullqueue", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect_small(s.addr, &s.key).await;
    fb.pair(&mut s.lobby).await;
    let _guard = steve(&s).await;
    fill_queue(&s).await;
    s.bridge.connecting(STEVE, "lobby");
    // The bridge reads again and gets everything that was queued.
    while fb.next_of(method::PERM_SET, 500).await.is_some() {}
    s.bridge.perms_changed(STEVE, Some("lobby"));
    let set = fb.perm_set().await.expect("the set again");
    assert_eq!(set.nodes, gamemode_set());
}

/// The bridge-test plugin (`bt …`, tests/plugins/bridge-test) built as
/// WebAssembly loads and reaches the bridge from the console.
#[tokio::test(flavor = "multi_thread")]
async fn bridge_test_plugin_calls_the_bridge() {
    let (dir, extra) = host_files("bt", false);
    let plugins = dir.join("plugins");
    std::fs::copy(
        wasm_plugin("pumbo-bridge-test-plugin"),
        plugins.join("bridge-test.wasm"),
    )
    .unwrap();
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/plugins/bridge-test/bridge-test.yml");
    std::fs::copy(manifest, plugins.join("bridge-test.yml")).unwrap();
    let mut s = setup_with("bt", 5000, Some(&extra)).await;
    let mut fb = FakeBridge::connect(s.addr, &s.key).await.unwrap();
    fb.pair(&mut s.lobby).await;
    let host = s.proxy.plugins.get().unwrap().clone();

    host.console("bt qs lobby").unwrap();
    let (id, m, args) = fb.command().await.unwrap();
    assert_eq!(m, method::Q_SERVER);
    let q: api::QServer = args.deserialized().unwrap();
    assert_eq!(q.server.as_deref(), Some("lobby"));
    fb.ok(id).await;
}
