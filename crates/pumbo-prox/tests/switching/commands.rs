//! Proxy commands and the command tree, cancelled and signed chat, the plugin host in play.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn command_tree_permissions_suggestions_and_collisions() {
    let lobby = Backend::start(Spec {
        commands: Some(vec!["help", "msg"]),
        ..spec("lobby")
    })
    .await;
    // This backend has its own /server: the proxy leaves it alone.
    let own = Backend::start(Spec {
        commands: Some(vec!["server"]),
        ..spec("own")
    })
    .await;
    let operator = pumbo_identity::offline_uuid("Admin");
    let cfg = config(
        &[("lobby", &lobby), ("own", &own)],
        &format!("commands:\n  operators: [{operator}]\n  sensitive: [login]\n"),
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let names = |p: &Player| -> Vec<String> {
        let t = p.commands.as_ref().unwrap();
        t.nodes[t.root as usize]
            .children
            .iter()
            .filter_map(|c| t.nodes[*c as usize].name.clone())
            .collect()
    };
    let mut admin = join(addr, "Admin").await;
    let mut guest = join(addr, "Guest").await;
    assert!(admin.pump(WAIT, |p| p.commands.is_some()).await.unwrap());
    assert!(guest.pump(WAIT, |p| p.commands.is_some()).await.unwrap());
    assert_eq!(
        names(&admin),
        [
            "help", "msg", "server", "glist", "send", "find", "alert", "prox"
        ]
    );
    assert_eq!(names(&guest), ["help", "msg", "server", "prox"]);
    // The proxy's nodes are a literal and a greedy string asking the server for suggestions.
    let t = admin.commands.as_ref().unwrap();
    let server = t
        .nodes
        .iter()
        .find(|n| n.name.as_deref() == Some("server") && !n.children.is_empty())
        .unwrap();
    let arg = &t.nodes[server.children[0] as usize];
    assert_eq!(arg.suggestions.as_deref(), Some("minecraft:ask_server"));
    // The client shows `/server <server>`.
    assert_eq!(arg.name.as_deref(), Some("server"));
    // Tab completion for proxy commands comes from the proxy.
    admin
        .c
        .send(&pumbo_protocol::packets::play::CommandSuggestion {
            id: 41,
            text: "/server lo".into(),
        })
        .await
        .unwrap();
    assert!(
        admin
            .pump(WAIT, |p| !p.suggestions.is_empty())
            .await
            .unwrap()
    );
    let s = &admin.suggestions[0];
    assert_eq!((s.id, s.start, s.length), (41, 8, 2));
    assert_eq!(
        s.matches
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["lobby"]
    );
    // A proxy command the player may not use is still the proxy's: an empty answer,
    // never the backend's suggestions for some other command of that name.
    guest
        .c
        .send(&pumbo_protocol::packets::play::CommandSuggestion {
            id: 42,
            text: "/send Ad".into(),
        })
        .await
        .unwrap();
    assert!(
        guest
            .pump(WAIT, |p| !p.suggestions.is_empty())
            .await
            .unwrap()
    );
    let s = &guest.suggestions[0];
    assert_eq!((s.id, s.start, s.length), (42, 8, 0));
    assert!(s.matches.is_empty());
    // /glist and /find for the operator.
    admin.command("glist").await.unwrap();
    assert!(
        message(&mut admin, "[lobby] (2): Admin, Guest").await,
        "{:?}",
        admin.messages
    );
    admin.command("find guest").await.unwrap();
    assert!(message(&mut admin, "Guest is on lobby.").await);
    // /prox: the help (only what the sender may use) and the version.
    admin.command("prox").await.unwrap();
    assert!(message(&mut admin, "PumboProx 0.").await);
    // Descriptions are aligned in pixels: compare words.
    let words = |m: &String| m.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(message(&mut admin, "Players on each server").await);
    assert!(
        admin
            .messages
            .iter()
            .any(|m| words(m).contains("/glist Players on each server"))
    );
    assert!(message(&mut admin, "Reloads").await);
    assert!(
        admin
            .messages
            .iter()
            .any(|m| words(m).contains("reload Reloads"))
    );
    // Without the plugin host its commands are not listed.
    assert!(!admin.messages.iter().any(|m| m.contains("plugins")));
    guest.command("prox help").await.unwrap();
    assert!(message(&mut guest, "· Proxy   /prox").await);
    assert!(message(&mut guest, "Proxy version").await);
    assert!(
        guest
            .messages
            .iter()
            .any(|m| words(m).contains("version Proxy version"))
    );
    assert!(!guest.messages.iter().any(|m| m.contains("/glist")));
    admin.command("prox version").await.unwrap();
    assert!(
        message(&mut admin, "protocols").await,
        "{:?}",
        admin.messages
    );
    // A guest's /glist goes to the backend.
    guest.command("glist").await.unwrap();
    assert!(
        until(&mut guest, &lobby, |l| l
            .commands
            .contains(&"glist".to_string()))
        .await
    );
    // /alert reaches everyone.
    admin.command("alert Restart soon").await.unwrap();
    assert!(
        message(&mut guest, "[Alert] Restart soon").await,
        "{:?}",
        guest.messages
    );
    // /send moves another player.
    admin.command("send Guest own").await.unwrap();
    next_login(&mut guest).await;
    // On "own" the backend's /server wins: not in the proxy's tree, sent to the backend.
    assert!(
        guest
            .pump(WAIT, |p| names(p) == ["server", "prox"])
            .await
            .unwrap()
    );
    guest.command("server lobby").await.unwrap();
    assert!(
        until(&mut guest, &own, |l| l
            .commands
            .contains(&"server lobby".to_string()))
        .await
    );
    // A sensitive command never reaches a backend.
    admin.command("login hunter2").await.unwrap();
    assert!(message(&mut admin, "Login is temporarily unavailable.").await);
    lobby.with(|l| assert!(l.commands.iter().all(|c| !c.contains("hunter2"))));
    admin.close().await;
    guest.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_chat_and_commands_become_chat_ack() {
    let lobby = Backend::start(spec("lobby")).await;
    let cfg = config(&[("lobby", &lobby)], "commands:\n  sensitive: [login]\n");
    let (proxy, addr) = start_proxy(&cfg).await;
    proxy.set_chat_filter(Some(Arc::new(
        |_p: &pumbo_core::profile::GameProfile, input: ChatInput<'_>| match input {
            ChatInput::Message(m) => m.contains("secret"),
            ChatInput::Command(c) => c.starts_with("msg"),
        },
    )));
    let mut p = join(addr, "Chatter").await;
    p.chat("hello", Some(2)).await.unwrap();
    p.chat("my secret", Some(3)).await.unwrap();
    p.signed_command("msg Bob a secret", &[("message", "a secret")], Some(4))
        .await
        .unwrap();
    p.command("msg Bob unsigned").await.unwrap();
    p.signed_command("login hunter2", &[("password", "hunter2")], Some(5))
        .await
        .unwrap();
    // A cancelled message without new acknowledgements needs no chat_ack.
    p.chat("secret again", Some(0)).await.unwrap();
    for i in 0..10 {
        p.chat(&format!("after {i}"), Some(1)).await.unwrap();
    }
    assert!(until(&mut p, &lobby, |l| l.chats.len() == 11).await);
    lobby.with(|l| {
        assert_eq!(l.chats[0], "hello");
        assert!(l.chats.iter().all(|c| !c.contains("secret")));
        assert_eq!(l.acks, [3, 4, 5]);
        assert!(l.commands.is_empty() && l.signed.is_empty(), "{l:?}");
    });
    assert!(p.disconnect.is_none());
    assert!(
        proxy
            .metrics
            .render()
            .contains("pumboprox_chat_cancelled_total 5")
    );
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn signed_chat_cancel_kick_policy() {
    let lobby = Backend::start(spec("lobby")).await;
    let cfg = config(&[("lobby", &lobby)], "").replace(
        "protocol: 777 }",
        "protocol: 777, signed-chat-cancel: kick }",
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    proxy.set_chat_filter(Some(Arc::new(|_p: &pumbo_core::profile::GameProfile, input: ChatInput<'_>| {
        matches!(input, ChatInput::Message(m) if m.contains("secret"))
    })));
    let mut p = join(addr, "Signer").await;
    // Unsigned (no chat session): dropping is safe, the player stays.
    p.chat("a secret", Some(1)).await.unwrap();
    p.chat("plain", None).await.unwrap();
    assert!(until(&mut p, &lobby, |l| l.chats == ["plain"]).await);
    // With a session the gap breaks the chain: this server wants a kick.
    let key = pumbo_testclient::ChatKey::generate().unwrap();
    p.start_chat_session(key, i64::MAX, vec![0; 256])
        .await
        .unwrap();
    p.chat("signed secret", None).await.unwrap();
    p.pump(WAIT, |_| false).await.unwrap();
    assert_eq!(
        p.disconnect.as_deref(),
        Some("Your message was blocked. Please reconnect.")
    );
    lobby.with(|l| assert_eq!(l.acks, [1]));
    proxy.stop();
}

// ---------------------------------------------------------------- E5

/// The test plugin of pumbo-host, built once for wasm32-wasip2.
fn test_plugin() -> std::path::PathBuf {
    static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/wasm-plugins");
        let status = std::process::Command::new(env!("CARGO"))
            .current_dir(&root)
            .args([
                "build",
                "--locked",
                "-p",
                "pumbo-host-test-plugin",
                "--target",
                "wasm32-wasip2",
            ])
            .args(["--profile", "plugin", "--target-dir"])
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success());
        target.join("wasm32-wasip2/plugin/pumbo_host_test_plugin.wasm")
    })
    .clone()
}

/// The plugin host in play (E5): a plugin command answered through the
/// session queue, `/pumbo` refused without permission, chat cancelled by
/// `on-chat`, `on-server-connect` denying and redirecting a switch,
/// `on-server-kicked` moving a kicked player to another server.
#[tokio::test(flavor = "multi_thread")]
async fn plugin_host_in_play() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-e5-play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("evt.yml"),
        "id: evt\nversion: 0.1.0\napi: \"0.1\"\nevents: [chat, server-connect, server-kicked]\n",
    )
    .unwrap();
    std::fs::copy(test_plugin(), dir.join("evt.wasm")).unwrap();
    let cfg = config(
        &[("lobby", &lobby), ("games", &games)],
        &format!("\nplugins:\n  dir: {:?}\n", dir.display().to_string()),
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let plugins = pumbo_prox::plugins::Plugins::start(&cfg, &proxy, Vec::new())
        .await
        .unwrap()
        .unwrap();
    proxy.plugins.set(plugins).unwrap();

    let mut p = join(addr, "nogames_a").await;
    p.command("echo hello plugins").await.unwrap();
    assert!(
        message(&mut p, "echo hello plugins").await,
        "{:?}",
        p.messages
    );
    p.command("pumbo").await.unwrap();
    assert!(
        message(&mut p, "do not have permission").await,
        "{:?}",
        p.messages
    );
    p.chat("echo:0", Some(1)).await.unwrap();
    p.chat("visible", Some(1)).await.unwrap();
    assert!(until(&mut p, &lobby, |l| l.chats.len() == 1).await);
    lobby.with(|l| assert_eq!(l.chats, ["visible"]));
    p.command("server games").await.unwrap();
    assert!(message(&mut p, "games closed").await, "{:?}", p.messages);
    assert_eq!(
        proxy.find_player("nogames_a").unwrap().server.as_deref(),
        Some("lobby")
    );
    p.close().await;

    // A join redirected by on-server-connect, then a kick moved by on-server-kicked.
    let mut q = join(addr, "togo_b").await;
    assert_eq!(
        proxy.find_player("togo_b").unwrap().server.as_deref(),
        Some("games")
    );
    games.ctl(Ctl::Kick("redirect me"));
    next_login(&mut q).await;
    assert_eq!(
        proxy.find_player("togo_b").unwrap().server.as_deref(),
        Some("lobby")
    );
    assert!(q.disconnect.is_none());
    q.close().await;
    proxy.stop();
}
