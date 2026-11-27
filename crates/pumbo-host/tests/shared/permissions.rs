//! Permissions from a provider: contexts, writes, the backend export, the provider choice.

use super::*;

/// The permission provider loads sets with contexts after the gates; bots
/// refused by a gate never reach it; failures deny or fall back to the file.
#[tokio::test(flavor = "multi_thread")]
async fn permission_provider_with_contexts() {
    let env = Env::new("perm-provider");
    env.plugin(
        "perm",
        "test",
        "events: [gate]\ngate: { name: auth }\npermission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.plugin("asker", "test", "");
    env.config_file("asker", "config.yml", "prefix: q\n");
    env.config_file(
        "perm",
        "config.yml",
        "report: 99\nperms:\n  - { node: pumbo.test.fly, value: true, ctx: global }\n  - { node: pumbo.test.fly, value: false, ctx: server=survival }\n  - { node: pumbo.test.kit, value: true, ctx: group=minigames }\n",
    );
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base, \"-pumbo.test.kit\"]\n",
    );
    let cfg = env.host_config("permissions: { provider: perm }\nserver-group:\n  - { name: minigames, servers: [bedwars] }\n");
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(99, "reporter", None));
    host.player_joined(player(1, "steve", None));
    assert!(!host.has_permission(1, "pumbo.test.fly", None));
    assert!(host.has_permission(1, "pumbo.test.base", None));
    assert_eq!(host.run_gates(1).await, GateOutcome::Pass);
    assert!(host.has_permission(1, "pumbo.test.fly", Some("lobby")));
    assert!(!host.has_permission(1, "pumbo.test.fly", Some("survival")));
    // Group of the provider beats the global entry of the file.
    assert!(host.has_permission(1, "pumbo.test.kit", Some("bedwars")));
    assert!(!host.has_permission(1, "pumbo.test.kit", Some("lobby")));
    host.player_server_changed(1, Some("survival".into()), false);
    assert!(!host.has_permission(1, "pumbo.test.fly", None));

    // Bots refused by the gate never reach the provider.
    for i in 10..30u64 {
        host.player_joined(player(i, &format!("deny_{i}"), None));
        assert!(matches!(host.run_gates(i).await, GateOutcome::Deny(_)));
    }
    // Steve only: once at his gate, and once more when the provider's start
    // (handing over permissions.yml, then reloading the players loaded so
    // far) ran after that gate, which a test alone is fast enough for.
    let loads: Vec<String> = bridge
        .messages(99)
        .into_iter()
        .filter(|m| m.starts_with("load "))
        .collect();
    assert!(
        (1..=2).contains(&loads.len()) && loads.iter().all(|m| m == "load steve"),
        "{:?}",
        bridge.messages(99)
    );

    // Offline check through the provider's service.
    let hasoff = ask(&host, &bridge, 1, "/qhasoff 5 pumbo.test.fly", "hasoff").await;
    assert_eq!(hasoff, "hasoff Ok(true)");

    // `set` needs permissions-write (see below), `replace` the configured
    // provider.
    let set = ask(&host, &bridge, 1, "/qpset pumbo.test.x true global", "pset").await;
    assert!(set.contains("permissions-write"), "{set}");
    let repl = ask(&host, &bridge, 1, "/qprepl", "prepl").await;
    assert!(
        repl.contains("only the configured permission provider"),
        "{repl}"
    );
    let repl = ask(&host, &bridge, 1, "/prepl", "prepl").await;
    assert_eq!(repl, "prepl Some(Ok(()))");
    assert!(!host.has_permission(1, "pumbo.test.fly", Some("lobby")));

    // The provider fails: deny, or the file layer only.
    env.config_file("perm", "config.yml", "report: 99\nfail_load: true\n");
    host.reload_plugin("perm").await.unwrap();
    host.player_joined(player(2, "alex", None));
    let r = host.run_gates(2).await;
    let GateOutcome::Deny(t) = r else {
        panic!("{r:?}")
    };
    assert!(
        t.plain_text()
            .contains("Permissions are temporarily unavailable")
    );
    let cfg = env.host_config("permissions: { provider: perm, on-load-failure: file-only }\n");
    let (host2, _) = start(cfg).await;
    host2.player_joined(player(3, "joe", None));
    assert_eq!(host2.run_gates(3).await, GateOutcome::Pass);
    assert!(host2.has_permission(3, "pumbo.test.base", None));
}

/// GAP1-01: `permissions.set` needs the manifest's `permissions-write` and
/// the owner's grant in the proxy config, and then only reaches nodes under
/// the plugin's own prefixes; never `*`, the proxy's, the backends' or
/// groups, not even for a plugin whose id owns them. Every change and every
/// refusal is logged.
#[tokio::test(flavor = "multi_thread")]
async fn permission_writes_need_a_grant_and_own_nodes() {
    logs();
    let env = Env::new("perm-write");
    env.plugin("shop", "test", "permissions-write: true");
    env.config_file("shop", "config.yml", "prefix: s\n");
    env.plugin("pumbo-proxy", "test", "permissions-write: true");
    env.config_file("pumbo-proxy", "config.yml", "prefix: x\n");

    // Asked for in the manifest, not granted.
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "steve", None));
    let set = ask(
        &host,
        &bridge,
        1,
        "/spset pumbo.shop.vip true global",
        "pset",
    )
    .await;
    assert!(set.contains("permissions-write is not granted"), "{set}");
    assert!(!host.has_permission(1, "pumbo.shop.vip", None));
    let log = logs();
    assert!(
        log.contains("asks for permissions-write; to allow it, add it to plugins.shop.grants"),
        "{log}"
    );
    host.shutdown().await;

    let cfg = env.host_config(
        "plugins:\n  shop: { grants: [permissions-write] }\n  pumbo-proxy: { grants: [permissions-write] }\n",
    );
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "steve", None));
    let set = ask(
        &host,
        &bridge,
        1,
        "/spset pumbo.shop.vip true global",
        "pset",
    )
    .await;
    assert_eq!(set, "pset Some(Ok(()))");
    assert!(host.has_permission(1, "pumbo.shop.vip", None));
    for (line, why) in [
        ("/spset * false global", "* is not for plugins"),
        (
            "/spset pumbo.proxy.reload true global",
            "pumbo.proxy.reload is not for plugins",
        ),
        (
            "/spset PUMBO.Proxy.op true global",
            "pumbo.proxy.op is not for plugins",
        ),
        (
            "/spset minecraft:op true global",
            "minecraft:op is not for plugins",
        ),
        (
            "/spset group.admin true global",
            "group.admin is not for plugins",
        ),
        (
            "/spset pumbo.* true global",
            "pumbo.* must start with pumbo.shop.",
        ),
        ("/spset pumbo.perms.edit true global", "must start with"),
        (
            "/xpset pumbo.proxy.reload true global",
            "pumbo.proxy.reload is not for plugins",
        ),
        (
            "/xpset minecraft:op true global",
            "minecraft:op is not for plugins",
        ),
    ] {
        let r = ask(&host, &bridge, 1, line, "pset").await;
        assert!(r.contains(why), "{line}: {r}");
    }
    assert!(!host.has_permission(1, "pumbo.proxy.reload", None));
    assert!(!host.has_permission(1, "pumbo.other", None));
    let log = logs();
    for want in [
        "permission changed plugin=shop player=Some(\"steve\") node=pumbo.shop.vip value=Some(true) ctx=Context::Global",
        "pumbo.proxy.reload is not for plugins to set plugin=pumbo-proxy player=Some(\"steve\")",
    ] {
        assert!(log.contains(want), "{want} in\n{log}");
    }
    host.shutdown().await;
}

/// PumboPerms spec §16: the provider gets permissions.yml at its start; once
/// it loaded a player its set replaces the file; when it is unloaded players
/// keep its set, and when it comes back the players are loaded again. A
/// named provider that is not installed, or a plugin that provides no
/// permissions, stops the start instead of leaving the file in charge.
#[tokio::test(flavor = "multi_thread")]
async fn provider_replaces_the_file_and_falls_back() {
    let env = Env::new("perm-fallback");
    env.plugin(
        "perm",
        "test",
        "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.config_file(
        "perm",
        "config.yml",
        "report: 99\nperms:\n  - { node: pumbo.test.fly, value: true, ctx: global }\n",
    );
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base]\nplayers:\n  Jeb_:\n    groups: [default]\n",
    );
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let file_sent = |b: &FakeBridge| b.messages(99).iter().any(|m| m.starts_with("file "));
    // Up to 30 s: a busy runner may still be starting the provider.
    for _ in 0..1500 {
        if file_sent(&bridge) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        file_sent(&bridge),
        "the provider got permissions.yml: {:?}",
        bridge.messages(99)
    );

    host.player_joined(player(1, "steve", None));
    assert!(
        host.has_permission(1, "pumbo.test.base", None),
        "before the load: the file"
    );
    assert_eq!(host.run_gates(1).await, GateOutcome::Pass);
    assert!(host.has_permission(1, "pumbo.test.fly", None));
    assert!(
        !host.has_permission(1, "pumbo.test.base", None),
        "the provider replaces the file"
    );

    // Unloaded: players online keep its set, a new one is refused.
    host.plugin("perm").unwrap().unload().await.unwrap();
    assert!(!host.has_permission(1, "pumbo.test.base", None));
    assert!(host.has_permission(1, "pumbo.test.fly", None));
    host.player_joined(player(2, "alex", None));
    assert!(matches!(host.run_gates(2).await, GateOutcome::Deny(_)));

    // Back: everyone past the gates is loaded from it again.
    host.reload_plugin("perm").await.unwrap();
    // Up to 30 s: the reloaded provider hands the file over and loads both.
    for _ in 0..1500 {
        if host.has_permission(2, "pumbo.test.fly", None)
            && host.has_permission(1, "pumbo.test.fly", None)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(host.has_permission(1, "pumbo.test.fly", None));
    assert!(host.has_permission(2, "pumbo.test.fly", None));
    assert!(!host.has_permission(2, "pumbo.test.base", None));
    host.shutdown().await;

    // A named provider that is not installed: a start error, not the file.
    let fails = async |extra: &str| {
        Host::start(env.host_config(extra), Arc::new(FakeBridge::default()))
            .await
            .unwrap_err()
            .to_string()
    };
    let err = fails("permissions: { provider: nothere }\n").await;
    assert!(
        err.contains("permissions.provider: nothere is not installed")
            && err.contains("put its .wasm back, or set permissions.provider: file"),
        "{err}"
    );
    env.plugin("plain", "test", "");
    let err = fails("permissions: { provider: plain }\n").await;
    assert!(err.contains("plain provides no permissions"), "{err}");
    // `file`: the plugin is installed but not asked.
    let (host3, _) = start(env.host_config("permissions: { provider: file }\n")).await;
    host3.player_joined(player(4, "ann", None));
    assert_eq!(host3.run_gates(4).await, GateOutcome::Pass);
    assert!(host3.has_permission(4, "pumbo.test.base", None));
    assert!(!host3.has_permission(4, "pumbo.test.fly", None));
}

/// A `permissions.yml` with thousands of players is larger than a plugin's
/// call may be; the host still hands it to the provider.
#[tokio::test(flavor = "multi_thread")]
async fn large_permissions_file_reaches_the_provider() {
    let env = Env::new("perm-large-file");
    env.plugin(
        "perm",
        "test",
        "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.config_file("perm", "config.yml", "report: 99\n");
    let mut file = String::from("groups:\n  vip: {}\nplayers:\n");
    for i in 0..5000 {
        file.push_str(&format!(
            "  00000000-0000-4000-8000-{i:012}: {{ groups: [vip] }}\n"
        ));
    }
    env.file("permissions.yml", &file);
    let (host, bridge) = start(env.host_config(PERM)).await;
    host.player_joined(player(99, "reporter", None));
    let size = |b: &FakeBridge| {
        b.messages(99)
            .iter()
            .find_map(|m| m.strip_prefix("file ")?.parse::<usize>().ok())
    };
    // Up to 30 s: a busy runner may still be starting the provider.
    for _ in 0..1500 {
        if size(&bridge).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let got = size(&bridge).unwrap_or(0);
    assert!(
        got > 256 * 1024,
        "the provider got {got} bytes: {:?}",
        bridge.messages(99)
    );
    host.shutdown().await;
}

/// Namespace wildcards reach the backend, minus the broader one Pumpkin would
/// read before the narrower deny.
#[tokio::test(flavor = "multi_thread")]
async fn backend_permissions_keep_namespace_wildcards() {
    let env = Env::new("backend-wildcards");
    env.file(
        "permissions.yml",
        "groups:\n  mod:\n    permissions: [\"pumbobans:*\", \"-pumbobans:exempt.*\"]\nplayers:\n  bob:\n    groups: [mod]\n",
    );
    let (host, _) = start(env.host_config("")).await;
    host.player_joined(player(1, "bob", Some("survival")));
    assert!(host.has_permission(1, "pumbobans:ban", Some("survival")));
    let catalog = ["pumbobans:ban".to_string(), "pumbobans:exempt.ban".into()];
    let got = host.backend_permissions(1, "survival", &catalog);
    assert_eq!(got.get("pumbobans:exempt.*"), Some(&false), "{got:?}");
    assert_eq!(got.get("pumbobans:*"), None, "{got:?}");
    assert_eq!(
        pumpkin_model::pumpkin_has(&got, "pumbobans:ban"),
        Some(true)
    );
    assert_eq!(
        pumpkin_model::pumpkin_has(&got, "pumbobans:exempt.ban"),
        Some(false)
    );
    host.shutdown().await;
}

/// A running provider that fails the export still marks the export as
/// proxy-rules.
#[tokio::test(flavor = "multi_thread")]
async fn export_keeps_proxy_rules_when_the_provider_fails() {
    let env = Env::new("export-proxy-rules");
    env.plugin(
        "perm",
        "test",
        "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }",
    );
    env.file(
        "permissions.yml",
        "groups:\n  default:\n    permissions: [pumbo.test.base]\n",
    );
    let (host, _) = start(env.host_config(PERM)).await;
    wait_status(&host, "perm", LONG, |s| *s == Status::Running).await;
    let text = host.permissions_export("survival").await;
    let x: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(x["proxy-rules"], serde_json::json!(true), "{text}");
    host.shutdown().await;
}

/// Two plugins whose ids map to the same `pumbo.<name>.` prefix stop the
/// start, so one cannot declare defaults for the other's nodes.
#[tokio::test(flavor = "multi_thread")]
async fn shared_permission_prefix_fails_start() {
    let env = Env::new("shared-prefix");
    env.plugin(
        "pumbo-x",
        "test",
        "permissions:\n  - { node: pumbo.x.y, description: Y }",
    );
    env.plugin(
        "x",
        "test",
        "permissions:\n  - { node: pumbo.x.y, description: Y, default: true }",
    );
    let err = Host::start(env.host_config(""), Arc::new(FakeBridge::default()))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("pumbo.x.") && err.contains("pumbo-x") && err.contains(" x"),
        "{err}"
    );
}

/// `permissions.provider: auto` takes only pumbo-perms. Another provider
/// alone stops the start (its id or `file` goes into permissions.provider);
/// next to pumbo-perms it is not used. Only the chosen plugin provides
/// `pumbo:permissions`, and `services.providers` cannot pick another one.
#[tokio::test(flavor = "multi_thread")]
async fn auto_takes_only_pumbo_perms() {
    logs();
    let env = Env::new("auto-provider");
    env.plugin("perm-a", "test", PROVIDER);
    env.plugin("perm-b", "test", PROVIDER);
    let fails = async |extra: &str| {
        Host::start(env.host_config(extra), Arc::new(FakeBridge::default()))
            .await
            .unwrap_err()
            .to_string()
    };
    let err = fails("").await;
    assert!(
        err.contains("auto, which picks only pumbo-perms; perm-a, perm-b also provides")
            && err.contains(
                "set permissions.provider: perm-a to use it, or permissions.provider: file"
            ),
        "{err}"
    );
    let err = fails(
        "permissions: { provider: perm-b }\nservices:\n  providers: { \"pumbo:permissions\": perm-a }\n",
    )
    .await;
    assert!(err.contains("services.providers chooses perm-a"), "{err}");
    // Named: the other provider of the same version is no conflict.
    let (host, _) = start(env.host_config("permissions: { provider: perm-b }\n")).await;
    host.shutdown().await;
    let (host, _) = start(env.host_config("permissions: { provider: file }\n")).await;
    host.shutdown().await;

    env.plugin("pumbo-perms", "test", PROVIDER);
    let (host, _) = start(env.host_config("")).await;
    host.shutdown().await;
    let log = logs();
    assert!(
        log.contains(
            "perm-a also provides permissions and is not used: permissions.provider is auto"
        ),
        "{log}"
    );
}
