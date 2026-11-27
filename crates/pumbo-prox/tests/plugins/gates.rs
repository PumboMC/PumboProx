//! Login gates and the plugin folder: gates decide, hold and kick; reload and placeholders.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn gate_plugin_decides_at_login() {
    let dir = plugin_dir("gate", true);
    let text = config(&dir);
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();

    assert_eq!(
        login(addr, "deny_steve").await.as_deref(),
        Some("denied by test gate")
    );
    // The settings sent with `login_acknowledged` are read before the gates.
    assert_eq!(
        login(addr, "locale_steve").await.as_deref(),
        Some("locale pl_pl")
    );
    // ...and settings that arrive a moment later in their own segment. Another
    // name: the proxy may still be closing the first session.
    assert_eq!(
        login_with(addr, "locale_alex", Some(Duration::from_millis(100)))
            .await
            .as_deref(),
        Some("locale pl_pl")
    );
    // Passes the gate (held, then released by the plugin); then the proxy
    // tries the (unreachable) server.
    for name in ["hold_alex", "notch"] {
        let after = login(addr, name).await.unwrap_or_default();
        assert!(!after.contains("denied"), "{name}: {after}");
    }
}

/// A login dropped by its timeout while a plugin works on the profile
/// leaves no player behind in the plugin host.
#[tokio::test(flavor = "multi_thread")]
async fn cancelled_login_leaves_no_player() {
    let dir = plugin_dir("cancel", true);
    std::fs::write(
        dir.join("auth.yml"),
        "id: auth\nversion: 0.1.0\napi: \"0.1\"\nevents: [gate, profile]\ngate: { name: auth }\nprofile: { priority: 0 }\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("auth")).unwrap();
    std::fs::write(dir.join("auth/config.yml"), "tag: slow\n").unwrap();
    let text = config(&dir);
    let (proxy, _) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    let profile = pumbo_core::profile::GameProfile {
        id: Uuid::from_u128(7),
        name: "steve".into(),
        properties: Vec::new(),
    };
    let conn = pumbo_prox::plugins::connection("127.0.0.1:5000".parse().unwrap(), "localhost", 0);
    let login = tokio::time::timeout(
        Duration::from_millis(300),
        plugins.joined(profile, false, conn),
    );
    assert!(login.await.is_err(), "the login timed out");
    for _ in 0..100 {
        if plugins.host.player(1).is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        plugins.host.player(1).is_none(),
        "the host forgot the player"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_required_gate_closes_login() {
    let dir = plugin_dir("missing", false);
    let text = config(&dir);
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();
    let kick = login(addr, "steve").await.unwrap();
    assert!(kick.contains("temporarily unavailable"), "{kick}");
}

/// E6: a gate plugin holds the player in a virtual world through WIT
/// `virtual` (world, map, experience, title), the player's command comes back
/// as an input, `virtual.release` lets the gate pass and the player reaches
/// the server without a disconnect. For 767 and 777.
#[tokio::test(flavor = "multi_thread")]
async fn gate_plugin_holds_in_a_virtual_world() {
    let (backend, log) = common::backend().await;
    let dir = plugin_dir("virtual", true);
    let text = config_with(&dir, &backend.to_string());
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();
    for (i, protocol) in [767, 777].into_iter().enumerate() {
        let name = format!("virtual_{protocol}");
        let mut p = pumbo_testclient::Player::join(
            addr,
            module(protocol),
            pumbo_testclient::JoinOptions::new(&name),
        )
        .await
        .unwrap();
        assert_eq!(p.logins[0].dimension, "pumbo:virtual", "{protocol}");
        let wait = Duration::from_secs(15);
        assert!(
            p.pump(wait, |p| !p.maps.is_empty() && !p.titles.is_empty())
                .await
                .unwrap(),
            "{protocol}: map and title from the plugin: {:?}",
            p.disconnect
        );
        assert_eq!(p.titles[0], "Plugin world");
        assert_eq!(p.maps[0].patch.as_ref().unwrap().colors[0], 34);
        p.command("release").await.unwrap();
        assert!(
            p.pump(wait, |p| p.logins.len() == 2).await.unwrap(),
            "{protocol}: released: {:?}",
            p.disconnect
        );
        assert_eq!(p.logins[1].dimension, "minecraft:overworld");
        assert_eq!(log.joins.load(std::sync::atomic::Ordering::SeqCst), i + 1);
        p.pump(Duration::from_millis(300), |_| false).await.unwrap();
        assert!(p.disconnect.is_none());
        p.close().await;
    }
}

/// A reload reads the whole file, the host sections too, before it changes
/// anything: a broken host section keeps the old config. A good file applies
/// the log level at once and names the changes that wait for a restart.
#[tokio::test(flavor = "multi_thread")]
async fn reload_checks_the_whole_file_first() {
    let dir = plugin_dir("reload", false);
    let perms = dir.join("permissions.yml");
    let text = format!(
        "{}\npermissions:\n  file: {:?}\n",
        config(&dir),
        perms.display().to_string()
    );
    let file = dir.join("pumboprox.yml");
    std::fs::write(&file, &text).unwrap();
    let (proxy, _) = common::start_proxy_at(&text, Some(file.clone())).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();

    let more = text.replace(
        "servers:\n",
        "servers:\n  extra: { address: \"127.0.0.1:2\" }\n",
    );
    let broken = more.replace(
        "required-gates: [auth]",
        "required-gates: [auth]\n  memory-mb: lots",
    );
    std::fs::write(&file, broken).unwrap();
    let err = proxy.reload().unwrap_err();
    assert!(err.contains("invalid u32 at line"), "{err}");
    assert!(!proxy.runtime().config.servers.contains_key("extra"));
    // A permissions file that does not load: the old config stays too.
    std::fs::write(&file, &more).unwrap();
    std::fs::write(&perms, "groups: [").unwrap();
    assert!(proxy.reload().is_err());
    assert!(!proxy.runtime().config.servers.contains_key("extra"));
    std::fs::remove_file(&perms).unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let good = more
        .replace("127.0.0.1:0", &format!("127.0.0.1:{port}"))
        .replace("routing:", "logging:\n  level: error\n\nrouting:");
    std::fs::write(&file, &good).unwrap();
    assert_eq!(proxy.reload().unwrap(), ["listener"]);
    assert!(proxy.runtime().config.servers.contains_key("extra"));
    let level_now = tracing::enabled!(tracing::Level::WARN);
    // Levels per module apply with a reload too.
    let per_module = good.replace(
        "level: error\n",
        "level: error\n  filters:\n    pumbo_prox::check: debug\n",
    );
    std::fs::write(&file, &per_module).unwrap();
    proxy.reload().unwrap();
    let module_now = tracing::enabled!(target: "pumbo_prox::check", tracing::Level::DEBUG);
    let other_now = tracing::enabled!(target: "pumbo_host::check", tracing::Level::WARN);
    // A level that does not exist keeps the old config, with its line.
    let bad = good.replace("level: error", "level: verbose");
    std::fs::write(&file, &bad).unwrap();
    let err = proxy.reload().unwrap_err();
    let line = bad.lines().position(|l| l.contains("verbose")).unwrap() + 1;
    assert!(
        err.contains(&format!(
            "pumboprox.yml line {line}: logging.level \"verbose\" is not a level"
        )),
        "{err}"
    );
    let test_level = std::env::var("PUMBO_TEST_LOG").unwrap_or_else(|_| "warn".into());
    pumbo_prox::logging::set_level(&test_level).unwrap();
    assert!(!level_now, "logging.level applies with the reload");
    assert!(
        module_now && !other_now,
        "logging.filters apply with the reload"
    );
}

/// Placeholders in the MOTD come from the host's push values and caches
/// (§5.8.3): `%proxy_online%` and `%proxy_max%` without asking a plugin.
#[tokio::test(flavor = "multi_thread")]
async fn motd_placeholders() {
    let dir = plugin_dir("motd", true);
    let text = config(&dir).replace(
        "login:",
        "status:\n  motd: <gold>online %proxy_online% of %proxy_max%\n  max-players: 42\n\nlogin:",
    );
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();
    let (_, json) = pumbo_testclient::status(addr, module(777)).await.unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let motd = pumbo_text::Component::from_json_value(&v["description"])
        .unwrap()
        .plain_text();
    assert_eq!(motd, "online 0 of 42", "{json}");
}

/// `plugin unload` on the console while the gate holds a player in its
/// virtual world: the player is kicked with the gate failure text, never let
/// through; logins stay closed until `plugin load`.
#[tokio::test(flavor = "multi_thread")]
async fn unloading_the_holding_gate_kicks() {
    let (backend, log) = common::backend().await;
    let dir = plugin_dir("unload", true);
    let text = config_with(&dir, &backend.to_string());
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins.clone()).unwrap();
    let mut p = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("virtual_unload"),
    )
    .await
    .unwrap();
    let wait = Duration::from_secs(15);
    assert!(p.pump(wait, |p| !p.titles.is_empty()).await.unwrap());
    assert!(
        Some(plugins.admin(
            None,
            &["plugin".into(), "unload".into(), "auth".into()],
            &|_| true
        ))
        .is_some()
    );
    p.pump(wait, |p| p.disconnect.is_some()).await.unwrap();
    let kick = p.disconnect.clone().unwrap_or_default();
    assert!(kick.contains("Could not verify the connection"), "{kick}");
    assert_eq!(log.joins.load(std::sync::atomic::Ordering::SeqCst), 0);
    let refused = login(addr, "steve").await.unwrap_or_default();
    assert!(refused.contains("temporarily unavailable"), "{refused}");

    assert!(
        Some(plugins.admin(
            None,
            &["plugin".into(), "load".into(), "auth".into()],
            &|_| true
        ))
        .is_some()
    );
    let slot = plugins.host.plugin("auth").unwrap();
    for _ in 0..300 {
        if slot.status() == pumbo_host::Status::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        slot.status(),
        pumbo_host::Status::Running,
        "auth did not start again"
    );
    let after = login(addr, "deny_steve").await.unwrap_or_default();
    assert_eq!(after, "denied by test gate");
}

/// A title, the action bar and a boss bar a gate sends before the client is
/// in play (still in configuration) reach it after it joins the world.
#[tokio::test(flavor = "multi_thread")]
async fn gate_messages_before_play_are_kept() {
    let dir = plugin_dir("early", true);
    let text = config(&dir);
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin directory");
    proxy.plugins.set(plugins).unwrap();
    for protocol in [767, 777] {
        let mut p = pumbo_testclient::Player::join(
            addr,
            module(protocol),
            pumbo_testclient::JoinOptions::new(&format!("early_{protocol}")),
        )
        .await
        .unwrap();
        let shown = |p: &pumbo_testclient::Player| {
            !p.titles.is_empty()
                && !p.bossbars.is_empty()
                && p.kinds
                    .contains(&(Phase::Play, PacketKind::SetActionBarText))
        };
        assert!(
            p.pump(Duration::from_secs(15), shown).await.unwrap(),
            "{protocol}: titles {:?}, bars {:?}, {:?}",
            p.titles,
            p.bossbars,
            p.disconnect
        );
        assert_eq!(p.titles[0], "Early title");
        assert_eq!(p.bossbars, ["early bar"]);
        p.close().await;
    }
}

/// Every start makes a missing plugin directory: the host runs and
/// `prox plugins load` has a place.
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_plugin_directory_is_created() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-e5-created-{}", std::process::id()))
        .join("plugins");
    assert!(!dir.exists());
    let text = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nforwarding:\n  mode: none\nplugins:\n  dir: {:?}\n",
        dir.display().to_string()
    );
    let (proxy, _) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin host");
    assert!(dir.is_dir());
    assert!(plugins.host.plugins().is_empty());
    proxy.stop();
}
