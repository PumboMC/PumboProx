//! What operators and players may do with commands: `/pp`, operator nodes, claims, tab completion.

use super::*;

/// A proxy without servers (players wait in the Pumbox) and the test plugin
/// as `perms` with `short-name: perms`; `extra` goes into the config.
async fn pumbox_with_plugin(
    tag: &str,
    extra: &str,
) -> (
    std::sync::Arc<pumbo_prox::server::Proxy>,
    SocketAddr,
    std::sync::Arc<Plugins>,
) {
    let manifest = "id: perms\nversion: 0.1.0\napi: \"0.1\"\nshort-name: perms\n";
    pumbox_with(tag, extra, &test_plugin(), "perms", Some(manifest)).await
}

/// A proxy without servers and the plugin `wasm` as `id`, with `manifest`
/// next to it or the one built in.
async fn pumbox_with(
    tag: &str,
    extra: &str,
    wasm: &std::path::Path,
    id: &str,
    manifest: Option<&str>,
) -> (
    std::sync::Arc<pumbo_prox::server::Proxy>,
    SocketAddr,
    std::sync::Arc<Plugins>,
) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-e6-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(m) = manifest {
        std::fs::write(dir.join(format!("{id}.yml")), m).unwrap();
    }
    std::fs::copy(wasm, dir.join(format!("{id}.wasm"))).unwrap();
    let text = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         limits:\n  connections-per-ip-per-second: 1000\n  concurrent-per-ip: 1000\n\
         plugins:\n  dir: {:?}\n{extra}",
        dir.display().to_string()
    );
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin host");
    proxy.plugins.set(plugins.clone()).unwrap();
    let slot = plugins.host.plugin(id).unwrap();
    for _ in 0..600 {
        if slot.status() == pumbo_host::Status::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(slot.status(), pumbo_host::Status::Running);
    (proxy, addr, plugins)
}

/// Tab completion of `text` as the client asks for it.
async fn suggest(p: &mut pumbo_testclient::Player, id: i32, text: &str) -> Vec<String> {
    let before = p.suggestions.len();
    p.c.send(&pumbo_protocol::packets::play::CommandSuggestion {
        id,
        text: text.into(),
    })
    .await
    .unwrap();
    assert!(
        p.pump(Duration::from_secs(15), |p| p.suggestions.len() > before)
            .await
            .unwrap(),
        "no answer to {text}"
    );
    let last = p.suggestions.last().unwrap();
    assert_eq!(last.id, id);
    last.matches.iter().map(|m| m.text.clone()).collect()
}

/// `/pp <TAB>` asks the plugin's `suggest` first, then offers the plugin's
/// subcommands, not player names; past them the plugin's `suggest` answers,
/// or player names when it has nothing.
#[tokio::test(flavor = "multi_thread")]
async fn pp_tab_lists_subcommands() {
    let (proxy, addr, plugins) = pumbox_with_plugin("pp-tab", "").await;
    for line in ["reg pp", "reg user umbrella", "reg group umbrella"] {
        plugins.console(line);
    }
    let uuid = pumbo_identity::offline_uuid("Steve");
    let mut p = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("Steve"),
    )
    .await
    .unwrap();
    for _ in 0..600 {
        if plugins
            .visible_commands(uuid)
            .iter()
            .any(|(n, subs)| n == "pp" && subs.len() == 2)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(suggest(&mut p, 1, "/pp ").await, ["group", "user"]);
    assert_eq!(suggest(&mut p, 2, "/pp U").await, ["user"]);
    assert_eq!(suggest(&mut p, 3, "/pp user St").await, ["Steve"]);
    let echo = suggest(&mut p, 4, "/echo a  b").await;
    assert!(
        echo.len() == 1 && echo[0].starts_with("echo|a  b|"),
        "{echo:?}"
    );
    let first = suggest(&mut p, 5, "/echo ").await;
    assert!(
        first.len() == 1 && first[0].starts_with("echo||"),
        "{first:?}"
    );
    p.close().await;
    proxy.stop();
}

/// An operator from `commands.operators` uses `/prox plugins` and `/prox
/// debug`, which the `/prox` help shows them, and has `/pumbo` in the command
/// tree, without a permission entry; another player gets none of them.
#[tokio::test(flavor = "multi_thread")]
async fn operator_can_use_prox_plugins() {
    let uuid = pumbo_identity::offline_uuid("Owner");
    let (proxy, addr, plugins) =
        pumbox_with_plugin("operator", &format!("commands:\n  operators: [{uuid}]\n")).await;
    let mut p = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("Owner"),
    )
    .await
    .unwrap();
    p.command("prox plugins").await.unwrap();
    assert!(
        common::message(&mut p, "perms 0.1.0").await,
        "{:?}",
        p.messages
    );
    p.command("prox debug services").await.unwrap();
    assert!(
        common::message(&mut p, "Services:").await,
        "{:?}",
        p.messages
    );
    p.command("prox plugins reload perms").await.unwrap();
    assert!(
        common::message(&mut p, "perms reloaded").await,
        "{:?}",
        p.messages
    );
    assert!(
        !p.messages.iter().any(|m| m.contains("permission")),
        "{:?}",
        p.messages
    );
    let pumbo = |id| {
        plugins
            .visible_commands(id)
            .iter()
            .any(|(n, _)| n == "pumbo")
    };
    assert!(pumbo(uuid));
    let mut guest = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("Guest"),
    )
    .await
    .unwrap();
    for line in ["prox plugins", "prox debug services"] {
        let before = guest.messages.len();
        guest.command(line).await.unwrap();
        assert!(
            guest
                .pump(Duration::from_secs(15), |g| g.messages[before..]
                    .iter()
                    .any(|m| m.contains("You do not have permission")))
                .await
                .unwrap(),
            "{line}: {:?}",
            guest.messages
        );
    }
    assert!(
        !guest
            .messages
            .iter()
            .any(|m| m.contains("perms 0.1.0") || m.contains("Services:")),
        "{:?}",
        guest.messages
    );
    assert!(!pumbo(pumbo_identity::offline_uuid("Guest")));
    guest.close().await;
    p.close().await;
    proxy.stop();
}

/// `*` and `pumbo.proxy.*` do not grant the operator nodes (`op`, the
/// bridge key, route edits): only an entry for exactly the node does, and
/// `op` needs an operator anyway. A negated wildcard still takes them away.
/// Other `/prox` nodes still follow wildcards, and `/prox debug perms` shows
/// what is enforced.
#[tokio::test(flavor = "multi_thread")]
async fn wildcards_do_not_grant_operator_nodes() {
    use pumbo_prox::commands::{self, Source};
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-exact-perms-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("permissions.yml");
    std::fs::write(
        &file,
        "players:\n  Admin:\n    permissions: [\"*\"]\n  Staff:\n    permissions: [\"pumbo.proxy.*\"]\n  \
         Keeper:\n    permissions: [\"*\", pumbo.proxy.bridge.key, pumbo.proxy.route.edit, pumbo.proxy.op]\n  \
         Boss:\n    permissions: [\"*\", -pumbo.proxy.op]\n  \
         Locked:\n    permissions: [pumbo.proxy.route.edit]\n    server:\n      lobby: { permissions: [\"-pumbo.proxy.*\"] }\n  \
         Muted:\n    permissions: [\"-pumbo.proxy.*\"]\n",
    )
    .unwrap();
    let boss = pumbo_identity::offline_uuid("Boss");
    let muted = pumbo_identity::offline_uuid("Muted");
    let extra = format!(
        "permissions:\n  file: {:?}\ncommands:\n  operators: [{boss}, {muted}]\n",
        file.display().to_string()
    );
    let (proxy, addr, _plugins) = pumbox_with_plugin("exact-perms", &extra).await;
    let mut joined = Vec::new();
    for name in ["Admin", "Staff", "Keeper", "Boss", "Locked", "Muted"] {
        let p = pumbo_testclient::Player::join(
            addr,
            module(777),
            pumbo_testclient::JoinOptions::new(name),
        )
        .await
        .unwrap();
        joined.push(p);
    }
    let rt = proxy.runtime();
    let can = |name: &str, node: &str| {
        let who = Source::Player {
            id: pumbo_identity::offline_uuid(name),
            server: None,
        };
        commands::permitted(&proxy, &rt, &who, node)
    };
    for name in ["Admin", "Staff"] {
        for node in [
            "pumbo.proxy.op",
            "pumbo.proxy.bridge.key",
            "pumbo.proxy.route.edit",
        ] {
            assert!(!can(name, node), "{name} {node}");
        }
        for node in [
            "pumbo.proxy.reload",
            "pumbo.proxy.plugins",
            "pumbo.proxy.bridge",
        ] {
            assert!(can(name, node), "{name} {node}");
        }
    }
    assert!(can("Keeper", "pumbo.proxy.bridge.key"));
    assert!(can("Keeper", "pumbo.proxy.route.edit"));
    assert!(!can("Keeper", "pumbo.proxy.op"), "op needs an operator");
    assert!(
        !can("Boss", "pumbo.proxy.op"),
        "an exact entry takes it away"
    );
    assert!(can("Boss", "pumbo.proxy.bridge.key"), "an operator");
    // A wildcard denial still counts: on lobby, and for an operator.
    assert!(can("Locked", "pumbo.proxy.route.edit"));
    let on_lobby = Source::Player {
        id: pumbo_identity::offline_uuid("Locked"),
        server: Some("lobby"),
    };
    assert!(!commands::permitted(
        &proxy,
        &rt,
        &on_lobby,
        "pumbo.proxy.route.edit"
    ));
    assert!(!can("Muted", "pumbo.proxy.bridge.key"));
    assert!(!can("Muted", "pumbo.proxy.op"));

    let run = |name: &str, line: &str| {
        let who = Source::Player {
            id: pumbo_identity::offline_uuid(name),
            server: None,
        };
        commands::run(&proxy, &rt, &who, line)
            .unwrap()
            .lines
            .iter()
            .map(|l| l.plain_text())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let got = run("Admin", "prox op Staff");
    assert!(
        got.contains("Only an operator or the console may do that; * and pumbo.proxy.*"),
        "{got}"
    );
    let got = run("Staff", "prox route servers add lobby");
    assert!(
        got.contains("pumbo.proxy.route.edit needs an exact entry or an operator"),
        "{got}"
    );
    // The debug check shows the same rules.
    let got = run("Admin", "prox debug perms Admin pumbo.proxy.route.edit");
    assert!(
        got.contains("pumbo.proxy.route.edit = operators only"),
        "{got}"
    );
    let got = run("Admin", "prox debug perms Keeper pumbo.proxy.op");
    assert!(
        got.contains("pumbo.proxy.op = true") && got.contains("only for an operator"),
        "{got}"
    );
    let got = run(
        "Admin",
        "prox debug perms Locked pumbo.proxy.route.edit lobby",
    );
    assert!(got.contains("pumbo.proxy.route.edit = false"), "{got}");
    assert!(
        !proxy
            .runtime()
            .operators
            .contains(&pumbo_identity::offline_uuid("Staff"))
    );
    for p in joined {
        p.close().await;
    }
    proxy.stop();
}

/// `/pp` arguments complete on the proxy as on Pumpkin: online players, then
/// groups and permission nodes; the first word only what the player may use
/// (`PUMBO_PERMS_WASM`: a built `pumbo-perms.wasm`, run with `--ignored`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PUMBO_PERMS_WASM, a built pumbo-perms.wasm"]
async fn pp_tab_completes_arguments() {
    let wasm = std::env::var("PUMBO_PERMS_WASM").expect("PUMBO_PERMS_WASM");
    let (proxy, addr, plugins) = pumbox_with(
        "pp-args",
        "",
        std::path::Path::new(&wasm),
        "pumbo-perms",
        None,
    )
    .await;
    let mut p = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("Steve"),
    )
    .await
    .unwrap();
    let uuid = pumbo_identity::offline_uuid("Steve");
    for line in [
        "pp user Steve permission set * true",
        "pp creategroup vip",
        "pp group vip permission set minecraft:command.gamemode true",
    ] {
        plugins.console(line);
    }
    for _ in 0..600 {
        if plugins.permission(uuid, "pumbo.perms.user.info", None) == Some(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        suggest(&mut p, 1, "/pp user ")
            .await
            .contains(&"Steve".to_string())
    );
    assert!(
        suggest(&mut p, 2, "/pp user Steve parent add ")
            .await
            .contains(&"vip".to_string())
    );
    assert!(
        suggest(
            &mut p,
            3,
            "/pp user Steve permission set minecraft:command.game"
        )
        .await
        .contains(&"minecraft:command.gamemode".to_string())
    );
    let mut alex = pumbo_testclient::Player::join(
        addr,
        module(777),
        pumbo_testclient::JoinOptions::new("Alex"),
    )
    .await
    .unwrap();
    plugins.console("pp user Alex permission set pumbo.perms.user.info true");
    let alex_uuid = pumbo_identity::offline_uuid("Alex");
    for _ in 0..600 {
        if plugins.permission(alex_uuid, "pumbo.perms.user.info", None) == Some(true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut first = suggest(&mut alex, 4, "/pp ").await;
    first.sort();
    assert_eq!(first, ["help", "user"]);
    alex.close().await;
    p.close().await;
    proxy.stop();
}

/// An offline account claims the proxy only while the required login gate
/// `auth` runs; without it the claim is refused and the code stays.
#[tokio::test(flavor = "multi_thread")]
async fn offline_claim_needs_a_running_login_gate() {
    use pumbo_prox::commands::{self, Source};
    for (tag, wasm) in [("claim-gate", true), ("claim-no-gate", false)] {
        let dir = plugin_dir(tag, wasm);
        let text = format!(
            "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\nplugins:\n  dir: {:?}\n  required-gates: [auth]\n",
            dir.display().to_string()
        );
        let path = dir.join("pumboprox.yml");
        std::fs::write(&path, &text).unwrap();
        let (proxy, _) = common::start_proxy_at(&text, Some(path)).await;
        let plugins = Plugins::start(&text, &proxy, Vec::new())
            .await
            .unwrap()
            .expect("plugin directory");
        proxy.plugins.set(plugins).unwrap();
        if wasm {
            let slot = proxy.plugins.get().unwrap().host.plugin("auth").unwrap();
            for _ in 0..600 {
                if slot.status() == pumbo_host::Status::Running {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let code = commands::claim_code(&proxy).unwrap();
        let id = pumbo_identity::offline_uuid("Owner");
        let rt = proxy.runtime();
        let out = commands::run(
            &proxy,
            &rt,
            &Source::Player { id, server: None },
            &format!("prox claim {code}"),
        )
        .unwrap();
        let text = out.lines[0].plain_text();
        if wasm {
            assert!(text.contains("now an operator"), "{text}");
            assert!(proxy.runtime().operators.contains(&id));
        } else {
            assert!(text.contains("not premium"), "{text}");
            assert!(commands::claim_open(&proxy, &proxy.runtime()));
        }
        proxy.stop();
    }
}

/// `pumbo.proxy.join-full` from the permission plugin lets a player into a
/// full network, also with `permissions.load-at: after-gates` (the default),
/// where the plugin's set loads only after the gates.
#[tokio::test(flavor = "multi_thread")]
async fn join_full_from_the_permission_plugin_lets_a_player_in() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-join-full-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("perm")).unwrap();
    std::fs::write(
        dir.join("perm.yml"),
        "id: perm\nversion: 0.1.0\napi: \"0.1\"\npermission-provider: true\n\
         provides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }\n",
    )
    .unwrap();
    std::fs::copy(test_plugin(), dir.join("perm.wasm")).unwrap();
    std::fs::write(
        dir.join("perm/config.yml"),
        "perms:\n  - { node: pumbo.proxy.join-full, value: true, ctx: global }\n",
    )
    .unwrap();
    let text = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         limits:\n  connections-per-ip-per-second: 1000\n  concurrent-per-ip: 1000\n  max-players: 1\n\
         messages:\n  network-full: \"Full up\"\n\
         plugins:\n  dir: {:?}\npermissions:\n  provider: perm\n",
        dir.display().to_string()
    );
    let (proxy, addr) = start_proxy(&text).await;
    let plugins = Plugins::start(&text, &proxy, Vec::new())
        .await
        .unwrap()
        .expect("plugin host");
    proxy.plugins.set(plugins.clone()).unwrap();
    let slot = plugins.host.plugin("perm").unwrap();
    for _ in 0..600 {
        if slot.status() == pumbo_host::Status::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let join = |name: &'static str| {
        pumbo_testclient::Player::join(addr, module(777), pumbo_testclient::JoinOptions::new(name))
    };
    let first = join("First").await.unwrap();
    let second = join("Second").await;
    assert!(second.is_ok(), "{:?}", second.err().map(|e| e.to_string()));
    second.unwrap().close().await;
    first.close().await;
    proxy.stop();
}
