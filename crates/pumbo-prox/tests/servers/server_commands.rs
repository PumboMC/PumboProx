//! The route in the config file, servers seen by plugins and every command's arguments.

use super::*;

// ------------------------------------------------------------------ route

#[tokio::test(flavor = "multi_thread")]
async fn the_route_is_shown_and_changed_in_the_config_file() {
    let (proxy, addr, dir, lobby) = proxy("route", "Admin").await;
    let file = dir.join("../pumboprox.yml");
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    new_server(&proxy, &dir, "arena", &lobby).await;
    console(&proxy, "prox servers start arena");
    wait("ready", 20, || m.state("arena") == State::Ready).await;

    let shown = console(&proxy, "prox route").join("\n");
    for part in ["1 Domain", "Gates", "3 Servers", "1. lobby", "4 Fallback"] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    // A server run by the proxy goes first in routing.try.
    let said = console(&proxy, "prox route servers add arena 1");
    assert!(
        said[0].contains("Players now try arena as server 1"),
        "{said:?}"
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("# Test network\n"), "{text}");
    assert!(text.contains("  try: [arena, lobby]\n"), "{text}");
    assert_eq!(proxy.runtime().config.try_order(), ["arena", "lobby"]);
    // A domain of its own, also for a server of the proxy.
    console(&proxy, "prox route servers move arena 2");
    assert_eq!(proxy.runtime().config.try_order(), ["lobby", "arena"]);
    console(&proxy, "prox route host set Play.Example.org arena");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("  play.example.org: [arena]\n")
    );
    let mut opts = JoinOptions::new("Admin");
    opts.host = "play.example.org".into();
    let mut p = Player::join(addr, module(777), opts).await.unwrap();
    assert!(p.pump(WAIT, |p| !p.logins.is_empty()).await.unwrap());
    let id = pumbo_identity::offline_uuid("Admin");
    wait("on arena", 5, || {
        proxy.server_of(id).as_deref() == Some("arena")
    })
    .await;
    p.close().await;
    console(&proxy, "prox route host remove play.example.org");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("forced-hosts: {}\n")
    );
    assert!(proxy.runtime().config.forced_hosts.is_empty());

    // Refused changes leave the file as it is.
    let before = std::fs::read_to_string(&file).unwrap();
    for (line, why) in [
        ("prox route servers add ghost", "no server named ghost"),
        ("prox route servers add lobby", "in the list already"),
        ("prox route servers move lobby 9", "position 9"),
        ("prox route host set bad_domain! lobby", "not a domain"),
        ("prox route gates require auth", "plugin host is off"),
    ] {
        let said = console(&proxy, line).join("\n");
        assert!(said.contains(why), "{line}: {said}");
        clean(&said);
    }
    console(&proxy, "prox route servers remove arena");
    let last = console(&proxy, "prox route servers remove lobby").join("\n");
    assert!(last.contains("the last server stays"), "{last}");
    assert_eq!(proxy.runtime().config.try_order(), ["lobby"]);
    assert_ne!(std::fs::read_to_string(&file).unwrap(), before);
    m.shutdown().await;
}

/// Plugins see servers of the proxy made after the start, with their state:
/// offline when created, online when ready, offline when stopped, gone
/// when deleted.
#[tokio::test(flavor = "multi_thread")]
async fn plugins_see_servers_made_after_the_start() {
    let (proxy, _, dir, lobby) = proxy("plugins", "Admin").await;
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    let host_text = format!(
        "plugins:\n  dir: \"{}\"\n",
        common::toml_path(&dir.join("../plugins"))
    );
    let plugins = pumbo_prox::plugins::Plugins::start(&host_text, &proxy, Vec::new())
        .await
        .unwrap()
        .unwrap();
    proxy.plugins.set(plugins.clone()).unwrap();
    let status = |name: &str| {
        plugins
            .host
            .render_now(&format!("%server_status:{name}%"), &[], None)
            .plain_text()
    };
    assert_eq!(status("lobby"), "online");
    new_server(&proxy, &dir, "later", &lobby).await;
    assert_eq!(status("later"), "offline");
    console(&proxy, "prox servers start later");
    wait("online for plugins", 20, || status("later") == "online").await;
    console(&proxy, "prox servers stop later");
    wait("offline for plugins", 20, || status("later") == "offline").await;
    console(&proxy, "prox servers delete later confirm");
    wait("gone for plugins", 20, || status("later") != "offline").await;
    m.shutdown().await;
}

/// A server in the config file wins over a server of the proxy whose name
/// differs only in letter case: both would share one permission context.
#[tokio::test(flavor = "multi_thread")]
async fn a_config_server_wins_over_a_proxy_server_in_any_case() {
    let (proxy, _, dir, lobby) = proxy("case", "Admin").await;
    let file = dir.join("../pumboprox.yml");
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    new_server(&proxy, &dir, "arena", &lobby).await;
    let text = std::fs::read_to_string(&file).unwrap();
    let own = format!("  Arena: {{ address: \"{lobby}\" }}\n  lobby: {{");
    std::fs::write(&file, text.replace("  lobby: {", &own)).unwrap();
    proxy.reload().unwrap();
    let names: Vec<String> = proxy
        .runtime()
        .backends
        .iter()
        .map(|b| b.name.clone())
        .collect();
    assert!(names.contains(&"Arena".to_string()), "{names:?}");
    assert!(!names.contains(&"arena".to_string()), "{names:?}");
    m.shutdown().await;
}

// ------------------------------------------------------------------ arguments

/// Every command with no, too few, wrong and right arguments, and Tab at every
/// position.
#[tokio::test(flavor = "multi_thread")]
async fn every_command_answers_its_arguments() {
    let (proxy, _, dir, lobby) = proxy("args", "Admin").await;
    let m = proxy.servers.get().unwrap().clone();
    let _cleanup = Cleanup(m.clone());
    new_server(&proxy, &dir, "arena", &lobby).await;
    let rt = proxy.runtime();
    let id = pumbo_identity::offline_uuid("Admin");
    let player = Source::Player {
        id,
        server: Some("lobby"),
    };
    let run = |source: &Source<'_>, line: &str| {
        let r = commands::run(&proxy, &rt, source, line).unwrap();
        let text = r
            .lines
            .iter()
            .map(|l| l.plain_text())
            .collect::<Vec<_>>()
            .join("\n");
        (text, r.connect)
    };
    let (_, to) = run(&player, "server lobby");
    assert_eq!(to.as_deref(), Some("lobby"));
    for (line, want) in [
        ("server", "You are on lobby"),
        ("server ghost", "There is no server named ghost"),
        (
            "server stop arena",
            "Did you mean /prox servers stop arena?",
        ),
    ] {
        let (text, _) = run(&player, line);
        assert!(text.contains(want), "{line}: {text}");
    }
    for (line, want) in [
        ("send", "Usage: /send <player|all|current> <server>"),
        ("send Steve", "Usage: /send"),
        ("send Steve nowhere", "There is no server named nowhere"),
        ("send Steve lobby", "Steve is not online"),
        ("send all lobby", "Sending 0 player(s) to lobby"),
        ("find", "Usage: /find <player>"),
        ("find Steve", "Steve is not online"),
        ("alert", "Usage: /alert <message>"),
        ("alert hi", "Alert sent to 0 player(s)"),
        ("prox", "PumboProx"),
        ("prox version", "protocols"),
        ("prox reload", "Config reloaded"),
        ("prox plugins", "plugin host is off"),
        ("prox bridge", "bridge is off"),
        ("prox download", "Server software: pumpkin"),
        ("prox download nope", "Unknown server software nope"),
        ("prox download paper", "coming soon"),
        ("prox download stop", "No downloads are running"),
        ("prox download help", "· Server software"),
        ("prox servers", "Servers run by the proxy (1)"),
        ("prox servers bogus", "Unknown command bogus"),
        ("prox servers start", "Usage: /prox servers start <name>"),
        ("prox servers start ghost", "No server named ghost"),
        ("prox servers start lobby", "lobby is not run by the proxy"),
        ("prox servers logs arena", "arena: last"),
        ("prox servers delete arena", "This stops arena"),
        ("prox servers new", "Usage: /prox servers new <name>"),
        ("prox servers new BAD", "Creating bad"),
        ("prox servers help", "· Servers"),
        ("prox route help", "· Way into the network"),
        ("prox route", "3 Servers"),
        (
            "prox route servers add",
            "Usage: /prox route servers add <name>",
        ),
        ("prox route bogus", "Usage: /prox route"),
    ] {
        let (text, _) = run(&Source::Console, line);
        assert!(text.contains(want), "{line}: {text}");
        clean(&text);
    }
    let tab = |line: &str| {
        commands::suggest(&proxy, &rt, &Source::Console, line)
            .map(|(_, m)| m)
            .unwrap_or_default()
    };
    for (line, want) in [
        ("server ", &["arena", "lobby"][..]),
        ("send ", &["all", "current", "lobby"]),
        ("send all ", &["arena", "lobby"]),
        (
            "prox ",
            &[
                "servers", "download", "route", "plugins", "bridge", "debug", "reload",
            ],
        ),
        ("prox plugins ", &["reload", "load", "unload"]),
        ("prox bridge ", &["key"]),
        ("prox debug ", &["perms", "services"]),
        ("prox debug perms ", &["list"]),
        ("prox download ", &["pumpkin", "paper", "stop", "help"]),
        ("prox download pumpkin ", &["list"]),
        (
            "prox servers ",
            &["new", "start", "stop", "logs", "delete", "help"],
        ),
        ("prox servers start ", &["arena"]),
        ("prox servers logs arena ", &["20"]),
        ("prox servers delete arena ", &["confirm"]),
        ("prox servers new x ", &["latest", TAG]),
        ("prox servers new x latest ", &["default"]),
        ("prox route ", &["servers", "host", "gates", "help"]),
        ("prox route servers ", &["add", "remove", "move"]),
        ("prox route servers add ", &["arena", "lobby"]),
        ("prox route servers move lobby ", &["1"]),
        ("prox route host ", &["set", "remove"]),
        ("prox route host set play.example.org ", &["arena", "lobby"]),
        ("prox route gates ", &["require", "optional"]),
    ] {
        let got = tab(line);
        for w in want {
            assert!(got.iter().any(|g| g == w), "{line:?}: {w} not in {got:?}");
        }
    }
    // A managed server is not offered where only file servers fit, and back.
    assert!(!tab("prox servers start ").contains(&"lobby".to_string()));
}
