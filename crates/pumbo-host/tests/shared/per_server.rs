//! Plugins enabled per server, and config overlays that follow the player.

use super::*;

/// A plugin enabled on one server only (plan §11, E5): players elsewhere do
/// not see its commands or events; events without a server reach it.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_enabled_per_server() {
    let env = Env::new("scope");
    env.plugin(
        "surv",
        "test",
        "events: [chat, gate, context-changed]\ngate: { name: g }",
    );
    env.config_file("surv", "config.yml", "prefix: s\nreport: 1\n");
    let mut cfg = env.host_config(
        "server-group:\n  - { name: minigames, servers: [bedwars, skywars] }\nplugins:\n  surv:\n    servers: [survival]\n    groups: [minigames]\n    except: [skywars]\n",
    );
    // A missed chat deadline passes the message on, which a loaded runner hits.
    cfg.plugins.timeouts.insert(EventKind::Chat, 8_000);
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", None));
    // No server yet (gates): the plugin gets the event.
    host.player_joined(player(9, "deny_bot", None));
    assert!(matches!(host.run_gates(9).await, GateOutcome::Deny(_)));

    host.player_server_changed(1, Some("lobby".into()), false);
    let names = |id| {
        host.visible_commands(id)
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>()
    };
    assert!(!names(1).contains(&"secho".to_string()));
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/secho x"),
        CommandOutcome::NotOurs
    );
    assert_eq!(host.on_chat(1, "echo:0".into()).await, ChatReply::Pass);
    // Sensitive commands are never forwarded, even where the plugin is off.
    assert!(matches!(
        host.dispatch_command(CommandSender::Player(1), "/ssecret pw"),
        CommandOutcome::Refused(_)
    ));

    bridge.clear();
    host.player_server_changed(1, Some("survival".into()), false);
    assert!(bridge.count(|c| matches!(c, pumbo_host::PlayerCommand::CommandsChanged)) >= 1);
    assert!(names(1).contains(&"secho".to_string()));
    assert_eq!(ask(&host, &bridge, 1, "/secho x", "echo").await, "echo x");
    assert_eq!(host.on_chat(1, "echo:0".into()).await, ChatReply::Cancel);

    host.player_server_changed(1, Some("bedwars".into()), false);
    assert!(names(1).contains(&"secho".to_string()));
    host.player_server_changed(1, Some("skywars".into()), false);
    assert!(!names(1).contains(&"secho".to_string()));
    // Console commands always reach the plugin.
    assert_eq!(
        host.dispatch_command(CommandSender::Console, "/secho y"),
        CommandOutcome::Handled
    );
    // `context-changed` when the old or the new server is in the scope.
    wait_for("context events", LONG, || {
        bridge
            .messages(1)
            .contains(&"ctx 1 skywars from bedwars".to_string())
    })
    .await;
    let ctx: Vec<String> = bridge
        .messages(1)
        .into_iter()
        .filter(|m| m.starts_with("ctx "))
        .collect();
    assert!(
        ctx.contains(&"ctx 1 bedwars from survival".to_string()),
        "{ctx:?}"
    );
    assert!(
        ctx.contains(&"ctx 1 skywars from bedwars".to_string()),
        "{ctx:?}"
    );
}

/// Config overlays per server and group with the example plugin: the value
/// changes with the player's server without a restart; of two groups the
/// first in the config wins.
#[tokio::test(flavor = "multi_thread")]
async fn config_overlays_follow_the_player() {
    let env = Env::new("overlays");
    let manifest = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../plugins/example/pumbo-example.yml"
    ))
    .unwrap();
    let body: String = manifest
        .lines()
        .filter(|l| !l.starts_with("id:") && !l.starts_with("version:") && !l.starts_with("api:"))
        .collect::<Vec<_>>()
        .join("\n");
    env.plugin("pumbo-example", "example", &body);
    env.config_file("pumbo-example", "config.yml", "greeting: Hello\n");
    env.config_file(
        "pumbo-example",
        "servers/survival.yml",
        "greeting: Welcome to survival\n",
    );
    env.config_file("pumbo-example", "groups/arenas.yml", "greeting: Fight\n");
    env.config_file("pumbo-example", "groups/events.yml", "greeting: Party\n");
    let mut cfg = env.host_config(
        "server-group:\n  - { name: arenas, servers: [arena] }\n  - { name: events, servers: [arena, party] }\n",
    );
    // The greeting below is a cold pull: the longest deadline for a busy runner.
    cfg.placeholders.pull_timeout_ms = 250;
    let (host, bridge) = start(cfg).await;
    assert_eq!(
        host.plugin("pumbo-example").unwrap().status(),
        Status::Running
    );
    host.player_joined(player(1, "Steve", None));
    host.player_server_changed(1, Some("lobby".into()), false);
    let hello = ask(&host, &bridge, 1, "/hello", "[Example] Hello").await;
    assert_eq!(hello, "[Example] Hello, Steve! (hello #1)");
    host.player_server_changed(1, Some("survival".into()), false);
    assert_eq!(
        ask(&host, &bridge, 1, "/hello", "[Example]").await,
        "[Example] Welcome to survival, Steve! (hello #2)"
    );
    host.player_server_changed(1, Some("arena".into()), false);
    assert!(
        ask(&host, &bridge, 1, "/hello", "[Example]")
            .await
            .starts_with("[Example] Fight")
    );
    host.player_server_changed(1, Some("party".into()), false);
    assert!(
        ask(&host, &bridge, 1, "/hello", "[Example]")
            .await
            .starts_with("[Example] Party")
    );
    // The counter service and its push placeholder; the pull placeholder per context.
    assert_eq!(host.render_now("%hellos%", &[], Some(1)).plain_text(), "4");
    render_until(
        &host,
        "%example_greeting@survival%",
        1,
        "Welcome to survival",
    )
    .await;
    assert_eq!(host.validate_config("pumbo-example"), Ok(()));
}
