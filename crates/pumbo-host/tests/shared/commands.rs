//! Descriptions, `/pumbo` and plugin commands: restarts, tab completion, quoted arguments.

use super::*;

/// Description: actions with permissions checked by the host, config checked
/// before a reload (the plugin keeps the old one), secrets hidden, declared
/// metrics only, `/pumbo` and aliases, offline description.
#[tokio::test(flavor = "multi_thread")]
async fn descriptions_and_umbrella() {
    let env = Env::new("describe");
    env.plugin(
        "test",
        "test",
        "short-name: test\nshort-alias: tt\npermissions:\n  - { node: pumbo.test.kick, description: Kick }",
    );
    env.config_file("test", "config.yml", "api_key: s3cr3t\nlevel: 2\n");
    env.file(
        "permissions.yml",
        "players:\n  boss:\n    permissions: [pumbo.test.*, pumbo.proxy.plugins]\n",
    );
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "boss", None));
    host.player_joined(player(2, "nobody", None));

    let d = host.describe_json("test").unwrap();
    assert_eq!(d["actions"][0]["name"], "kick");
    assert_eq!(d["actions"][0]["params"][0]["kind"], "player");
    assert_eq!(d["metrics"][0]["name"], "hits");
    assert_eq!(
        d["config-schema"]["properties"]["api_key"]["x-pumbo-secret"],
        true
    );
    assert!(!d.to_string().contains("s3cr3t"));
    let view = host.config_view("test").unwrap();
    assert_eq!(view["api_key"], "***");
    assert_eq!(view["level"], 2);

    let kick =
        |p: u64| host.dispatch_command(CommandSender::Player(p), "/pumbotest kick Steve bye now");
    assert!(matches!(kick(2), CommandOutcome::Refused(_)));
    assert_eq!(kick(1), CommandOutcome::Handled);
    wait_for("action", LONG, || {
        bridge.messages(1).iter().any(|m| m.starts_with("action"))
    })
    .await;
    assert_eq!(
        bridge.messages(1)[0],
        "action kick player=Steve,reason=bye now by Actor::Player(1) level 2"
    );

    // A broken config is refused with the field; the plugin keeps the old one.
    env.config_file("test", "config.yml", "level: high\n");
    let r = host.dispatch_command(CommandSender::Player(1), "/pumbotest reload");
    let CommandOutcome::Refused(t) = r else {
        panic!("{r:?}")
    };
    assert!(
        t.plain_text().contains("config.yml: level: expected"),
        "{}",
        t.plain_text()
    );
    env.config_file("test", "config.yml", "level: 5\n");
    env.config_file("test", "servers/survival.yml", "levle: 3\n");
    let r = host.dispatch_command(CommandSender::Player(1), "/pumbotest reload");
    let CommandOutcome::Refused(t) = r else {
        panic!("{r:?}")
    };
    assert!(
        t.plain_text()
            .contains("servers/survival.yml: levle: unknown option"),
        "{}",
        t.plain_text()
    );
    bridge.clear();
    assert_eq!(kick(1), CommandOutcome::Handled);
    wait_for("old level", LONG, || {
        bridge.messages(1).iter().any(|m| m.ends_with("level 2"))
    })
    .await;
    env.config_file("test", "servers/survival.yml", "level: 3\n");
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/pumbotest reload"),
        CommandOutcome::Handled
    );
    wait_for("reloaded", LONG, || {
        bridge.messages(1).iter().any(|m| m == "Reloaded.")
    })
    .await;
    bridge.clear();
    assert_eq!(kick(1), CommandOutcome::Handled);
    wait_for("new level", LONG, || {
        bridge.messages(1).iter().any(|m| m.ends_with("level 5"))
    })
    .await;

    // Declared metrics only.
    assert_eq!(
        ask(&host, &bridge, 1, "/metric hits 3 x", "metric").await,
        "metric Ok(())"
    );
    assert!(
        ask(&host, &bridge, 1, "/metric nope 1", "metric")
            .await
            .contains("not declared")
    );
    assert!(
        host.render_metrics()
            .contains("pumbo_plugin_test_hits{kind=\"x\"} 3"),
        "{}",
        host.render_metrics()
    );

    let list = replies(host.dispatch_command(CommandSender::Player(1), "/pumbo"));
    assert!(list.iter().any(|l| l.starts_with("test 0.1.0")), "{list:?}");
    assert!(matches!(
        host.dispatch_command(CommandSender::Player(2), "/pumbo"),
        CommandOutcome::Refused(_)
    ));
    // `/pumbotest` and its short alias are in the command tree of who may use them.
    let tree = host.visible_commands(1);
    let own = tree.iter().find(|c| c.name == "pumbotest").unwrap();
    assert_eq!(own.aliases, ["tt"]);
    assert!(own.subcommands.contains(&"reload".to_string()), "{own:?}");
    assert!(own.subcommands.contains(&"kick".to_string()), "{own:?}");
    assert!(
        !host
            .visible_commands(2)
            .iter()
            .any(|c| c.name == "pumbotest")
    );
    let v = replies(host.dispatch_command(CommandSender::Console, "/pumbotest version"));
    assert_eq!(v, ["test 0.1.0 Running"]);
    // The short alias is `/pumbotest`; without a subcommand: the commands.
    let v = replies(host.dispatch_command(CommandSender::Console, "/tt version"));
    assert_eq!(v, ["test 0.1.0 Running"]);
    let help = replies(host.dispatch_command(CommandSender::Console, "/tt"));
    assert_eq!(help[0], "test 0.1.0   /pumbotest", "{help:?}");
    assert!(help.contains(&"kick".to_string()), "{help:?}");
    let perms = replies(host.proxy_admin(
        CommandSender::Console,
        &["perms".to_string(), "list".to_string()],
    ));
    assert!(perms.iter().any(|l| l.starts_with("pumbo.test.kick")));
    let check = replies(host.proxy_admin(
        CommandSender::Console,
        &[
            "perms".to_string(),
            "check".to_string(),
            "boss".to_string(),
            "pumbo.test.kick".to_string(),
        ],
    ));
    assert!(check[0].starts_with("pumbo.test.kick = true"), "{check:?}");
    // A server node without an entry is not denied by the proxy: the server decides.
    let check = replies(host.proxy_admin(
        CommandSender::Console,
        &[
            "perms".to_string(),
            "check".to_string(),
            "boss".to_string(),
            "minecraft:command.gamemode".to_string(),
            "survival".to_string(),
        ],
    ));
    assert!(
        check[0].contains("not set") && check[0].contains("the server decides"),
        "{check:?}"
    );

    // The same description without starting the plugin.
    let (json, check) = pumbo_host::describe_offline(env.host_config(""), "test")
        .await
        .unwrap();
    assert_eq!(json["actions"][1]["dangerous"], true);
    assert_eq!(check, Ok(()));
}

/// `pumboprox check-config` writes nothing: no plugin directories, no
/// default files; the built-in default config is what it checks.
#[tokio::test(flavor = "multi_thread")]
async fn checking_plugins_writes_nothing() {
    let env = Env::new("check-only");
    env.plugin("pumbo-example", "example", "");
    let results = pumbo_host::check_plugins(env.host_config(""))
        .await
        .unwrap();
    assert_eq!(results, [("pumbo-example".to_string(), Ok(()))]);
    let mut left: Vec<_> = std::fs::read_dir(env.plugins())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["pumbo-example.wasm", "pumbo-example.yml"]);
}

/// A subcommand under `/pumbo<short>` that does not exist for the sender
/// (here: virtual world only) is refused through the umbrella too, as the
/// plain command would be.
#[tokio::test(flavor = "multi_thread")]
async fn umbrella_refuses_hidden_subcommand() {
    let env = Env::new("umbrella-hidden");
    env.plugin("test", "test", "short-name: test");
    env.config_file("test", "config.yml", "prefix: u\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    assert_eq!(
        ask(&host, &bridge, 1, "/ureg limbo umbrella virtual", "reg").await,
        "reg Ok(())"
    );
    let r = host.dispatch_command(CommandSender::Player(1), "/pumbotest limbo");
    let CommandOutcome::Reply(lines) = r else {
        panic!("{r:?}")
    };
    assert!(
        lines[0].plain_text().contains("Unknown subcommand limbo"),
        "{lines:?}"
    );
    assert_eq!(
        host.dispatch_command(CommandSender::Console, "/pumbotest limbo"),
        CommandOutcome::Handled
    );
    host.shutdown().await;
}

/// While a plugin restarts its commands stay the proxy's: the player gets
/// an answer and the line never reaches a backend.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_command_waits_while_plugin_restarts() {
    let env = Env::new("command-restart");
    env.plugin("t", "test", "");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "steve", None));
    assert_eq!(ask(&host, &bridge, 1, "/echo hi", "echo").await, "echo hi");
    env.config_file("t", "config.yml", "fail_init: true\n");
    fail_by(&host, "t", CommandSender::Player(1), "/panic").await;
    wait_status(&host, "t", LONG, |s| {
        matches!(s, Status::InitFailed(_) | Status::Restarting(_))
    })
    .await;
    let CommandOutcome::Refused(t) = host.dispatch_command(CommandSender::Player(1), "/echo hi")
    else {
        panic!("the command went to the backend");
    };
    assert!(
        t.plain_text().contains("t is restarting"),
        "{}",
        t.plain_text()
    );
    env.config_file("t", "config.yml", "fail_init: false\n");
    host.reload_plugin("t").await.unwrap();
    assert_eq!(ask(&host, &bridge, 1, "/echo hi", "echo").await, "echo hi");
    host.shutdown().await;
}

/// A plugin built without the `suggest` export loads and runs its commands as
/// before; completing its arguments is left to the proxy.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_without_suggest_still_loads() {
    let env = Env::new("no-suggest");
    std::fs::copy(wasm("example"), env.plugins().join("pumbo-example.wasm")).unwrap();
    let (host, bridge) = start(env.host_config("")).await;
    assert_eq!(
        host.plugin("pumbo-example").unwrap().status(),
        Status::Running
    );
    host.player_joined(player(1, "Steve", None));
    let hello = ask(&host, &bridge, 1, "/hello", "[Example]").await;
    assert!(hello.contains("Steve"), "{hello}");
    assert_eq!(host.suggest_command(1, "hello St").await, None);
    host.shutdown().await;
}

/// Tab completion past a command's name goes to the plugin that owns it, also
/// through `/pumbo<short-name>`, with the arguments as typed, and to no other
/// plugin. A plugin with nothing to say, the name itself, a command the player
/// may not use and an answer past the command deadline get no answer; at most
/// 1000 entries of at most 256 bytes reach the player.
#[tokio::test(flavor = "multi_thread")]
async fn suggest_reaches_the_plugin_that_owns_the_command() {
    let env = Env::new("suggest");
    env.plugin("test", "test", "short-name: test");
    env.config_file("test", "config.yml", "prefix: u\n");
    env.plugin("other", "test", "");
    env.config_file("other", "config.yml", "prefix: v\n");
    let mut cfg = env.host_config("");
    // Room for 1000 suggestions on a busy runner, well short of `usleep 5000`.
    cfg.plugins.timeouts.insert(EventKind::Command, 1_500);
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", None));
    for line in ["/ureg uecho umbrella", "/ureg limbo umbrella virtual"] {
        assert_eq!(ask(&host, &bridge, 1, line, "reg").await, "reg Ok(())");
    }
    let s = |line: &'static str| host.suggest_command(1, line);
    assert_eq!(
        s("uecho a  \"b c\" ").await,
        Some(vec!["uecho|a  \"b c\" |1".to_string()])
    );
    assert_eq!(
        s("/pumbotest uecho x St").await,
        Some(vec!["uecho|x St|1".to_string()])
    );
    assert_eq!(s("uspin x").await, None);
    assert_eq!(s("uecho").await, None);
    assert_eq!(s("pumbotest limbo x").await, None);
    assert_eq!(s("hello x").await, None);
    assert_eq!(s("vecho y").await, Some(vec!["vecho|y|1".to_string()]));
    let many = s("uecho many").await.unwrap();
    assert_eq!(many.len(), 1000);
    assert_eq!(many[0], "0");
    assert_eq!(s("usleep 0").await, Some(vec!["slept".to_string()]));
    let t = Instant::now();
    assert_eq!(s("usleep 5000").await, None);
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    host.shutdown().await;
}

/// A plugin's main command (`/pp`) lists the umbrella commands the player may
/// use as its subcommands; a shortcut that is one of them (`/ban`) does not.
#[tokio::test(flavor = "multi_thread")]
async fn main_command_lists_umbrella_subcommands() {
    let env = Env::new("main-subs");
    env.plugin("test", "test", "short-name: test");
    env.config_file("test", "config.yml", "prefix: u\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    for line in [
        "/ureg alpha umbrella",
        "/ureg limbo umbrella virtual",
        "/ureg beta",
        "/ureg beta umbrella",
    ] {
        assert_eq!(ask(&host, &bridge, 1, line, "reg").await, "reg Ok(())");
    }
    let subs = |name: &str| {
        host.visible_commands(1)
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
            .subcommands
    };
    assert_eq!(subs("uecho"), ["alpha", "beta"]);
    assert!(subs("beta").is_empty());
    assert!(subs("usecret").is_empty());
    host.shutdown().await;
}

/// Spaces inside double quotes reach the plugin as typed; a quote that is
/// never closed groups nothing.
#[tokio::test(flavor = "multi_thread")]
async fn quoted_arguments_keep_their_spaces() {
    let env = Env::new("quoted");
    env.plugin("test", "test", "");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    assert_eq!(
        ask(&host, &bridge, 1, "/echo \"a  b\"   c", "echo").await,
        "echo \"a  b\" c"
    );
    assert_eq!(
        ask(&host, &bridge, 1, "/echo a \"b  -s", "echo").await,
        "echo a \"b -s"
    );
    host.shutdown().await;
}
