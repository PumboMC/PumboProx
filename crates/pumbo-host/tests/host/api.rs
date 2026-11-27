//! What the host offers a plugin: HTTP rules, profile patches, pre-login, commands, imports.

use super::*;

/// HTTP: no hosts in the manifest means no HTTP; a listed host that resolves
/// to 127.0.0.1 is refused; with private addresses allowed (tests use plain
/// http) the request works, with a neutral User-Agent and a size limit.
#[tokio::test(flavor = "multi_thread")]
async fn http_rules() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let heads = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let h2 = heads.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let heads = h2.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut n = 0;
                while !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf[n..]).await {
                        Ok(0) | Err(_) => return,
                        Ok(k) => n += k,
                    }
                }
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                heads.lock().unwrap().push(head.clone());
                let resp = if head.starts_with("GET /big") {
                    let body = vec![b'x'; 2 * 1024 * 1024];
                    let mut r =
                        format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len())
                            .into_bytes();
                    r.extend(body);
                    r
                } else if head.starts_with("GET /redirect") {
                    b"HTTP/1.1 302 Found\r\nlocation: http://example.com/\r\ncontent-length: 0\r\n\r\n".to_vec()
                } else {
                    b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello".to_vec()
                };
                let _ = s.write_all(&resp).await;
            });
        }
    });

    let env = Env::new("http");
    env.plugin("nohttp", "test", "");
    env.plugin("web", "test", "http: [localhost, \"127.0.0.1\"]");
    env.config_file("web", "config.yml", "prefix: w\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let ask = |line: &str| {
        assert_eq!(
            host.dispatch_command(CommandSender::Player(1), line),
            CommandOutcome::Handled
        )
    };
    ask("/http https://example.com/");
    ask(&format!("/whttp https://localhost:{port}/ok"));
    ask(&format!("/whttp https://127.0.0.1:{port}/ok"));
    ask(&format!("/whttp http://localhost:{port}/ok"));
    wait_for("4 answers", LONG, || bridge.messages(1).len() >= 4).await;
    assert!(
        bridge
            .messages(1)
            .iter()
            .all(|m| m == "http err HttpError::NotAllowed"),
        "{:?}",
        bridge.messages(1)
    );

    let env = Env::new("http-private");
    env.plugin("web", "test", "http: [localhost, \"127.0.0.1\"]");
    let mut cfg = env.host_config("");
    cfg.plugins.http_allow_private = true;
    cfg.plugins.http_allow_plain_for_tests = true;
    let (host, bridge) = start(cfg).await;
    host.player_joined(player(1, "a", None));
    for path in ["ok", "big", "redirect"] {
        let line = format!("/http http://127.0.0.1:{port}/{path}");
        bridge.clear();
        assert_eq!(
            host.dispatch_command(CommandSender::Player(1), &line),
            CommandOutcome::Handled
        );
        wait_for("answer", LONG, || !bridge.messages(1).is_empty()).await;
        let m = bridge.messages(1).remove(0);
        eprintln!("[result] {line}: {m}");
        match line.as_str() {
            l if l.ends_with("/ok") => assert_eq!(m, "http ok 200 hello"),
            l if l.ends_with("/big") => assert_eq!(m, "http err HttpError::TooLarge"),
            _ => assert_eq!(m, "http err HttpError::NotAllowed"),
        }
    }
    let heads = heads.lock().unwrap();
    let ok = heads
        .iter()
        .find(|h| h.starts_with("GET /ok"))
        .unwrap()
        .to_ascii_lowercase();
    assert!(
        ok.contains(&format!(
            "user-agent: pumboprox/{}",
            env!("CARGO_PKG_VERSION")
        )),
        "{ok}"
    );
}

/// Two plugins patch the profile in priority order and see earlier patches;
/// a plugin without `profile-properties` cannot change properties; premium
/// profiles stay untouched.
#[tokio::test(flavor = "multi_thread")]
async fn profile_patches_in_order() {
    let env = Env::new("profile");
    let m = |prio: i32, props: &str| {
        format!("events: [profile]\nprofile: {{ priority: {prio} }}\nprofile-properties: [{props}]")
    };
    env.plugin("skins", "test", &m(200, "\"trail\""));
    env.plugin("auth", "test", &m(100, "\"trail\""));
    env.plugin("rogue", "test", &m(300, ""));
    for (id, tag) in [("skins", "A"), ("auth", "B"), ("rogue", "C")] {
        env.config_file(id, "config.yml", &format!("tag: {tag}\nprefix: {id}\n"));
    }
    let (host, _) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let p = host.on_profile(1).await.unwrap();
    let trail: Vec<_> = p
        .properties
        .iter()
        .filter(|q| q.name == "trail")
        .map(|q| q.value.clone())
        .collect();
    assert_eq!(trail, ["BA"]);
    assert_eq!(host.player(1).unwrap().profile, p);

    let mut premium = player(2, "b", None);
    premium.online_mode = true;
    host.player_joined(premium);
    let p = host.on_profile(2).await.unwrap();
    assert!(p.properties.is_empty());
}

/// `on-pre-login` reaches every listener even after a `force-online`; the
/// first `force-*` counts, a `deny` anywhere wins (D-E7-2).
#[tokio::test(flavor = "multi_thread")]
async fn pre_login_reaches_every_plugin() {
    let env = Env::new("pre-login");
    for (id, answer) in [("a", "force-online"), ("b", "force-offline"), ("c", "deny")] {
        env.plugin(id, "test", "events: [pre-login]");
        env.config_file(
            id,
            "config.yml",
            &format!("prefix: {id}\npre_login: {answer}\nreport: 9\n"),
        );
    }
    let (host, bridge) = start(env.host_config("")).await;
    let pre = |name: &str| {
        host.on_pre_login(PreLoginEvent {
            connection: connection(),
            name: name.into(),
            claimed_uuid: None,
        })
    };
    assert_eq!(pre("steve").await, PreLogin::ForceOnline);
    assert_eq!(
        bridge.messages(9),
        ["pre a steve", "pre b steve", "pre c steve"]
    );
    bridge.clear();
    assert!(matches!(pre("deny_x").await, PreLogin::Deny(_)));
    assert_eq!(bridge.messages(9).len(), 3);
}

/// A synchronous export (`describe`) waiting on an async import traps the
/// instance in wasmtime 49 ("cannot block a synchronous task"); the host
/// reports it as a failed start and does not hang.
#[tokio::test(flavor = "multi_thread")]
async fn sync_export_waiting_on_async_import() {
    let env = Env::new("sync-async");
    env.plugin("bad", "test", "");
    env.config_file("bad", "config.yml", "bad_describe: true\n");
    let (host, _) = start(env.host_config("")).await;
    let s = wait_status(&host, "bad", LONG, |s| {
        matches!(s, Status::Restarting(_) | Status::Disabled(_))
    })
    .await;
    eprintln!("[result] describe blocking on an async import: {s:?}");
    let (Status::Restarting(msg) | Status::Disabled(msg)) = s else {
        unreachable!()
    };
    assert!(msg.contains("cannot block a synchronous task"), "{msg}");
    env.config_file("bad", "config.yml", "bad_describe: false\n");
    host.reload_plugin("bad").await.unwrap();
    assert_eq!(host.plugin("bad").unwrap().status(), Status::Running);
}

/// Commands: reserved names, conflicts between plugins, sensitive commands,
/// re-registration after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn commands_registration() {
    let env = Env::new("commands");
    env.plugin("a", "test", "");
    env.plugin("b", "test", "");
    env.config_file("b", "config.yml", "prefix: b\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "x", None));
    // One at a time: the two plugins answer concurrently.
    for (i, line) in [
        "/reg pumbo",
        "/reg server",
        "/reg hello",
        "/breg hello",
        "/breg Bad!",
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(
            host.dispatch_command(CommandSender::Player(1), line),
            CommandOutcome::Handled
        );
        wait_for("answer", LONG, || bridge.messages(1).len() > i).await;
    }
    let m = bridge.messages(1);
    assert!(m[0].contains("reserved by the proxy"), "{m:?}");
    assert!(m[1].contains("reserved by the proxy"), "{m:?}");
    assert_eq!(m[2], "reg Ok(())");
    assert!(m[3].contains("registered by a"), "{m:?}");
    assert!(m[4].contains("invalid command name"), "{m:?}");
    let visible: Vec<String> = host
        .visible_commands(1)
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert!(visible.contains(&"hello".to_string()) && visible.contains(&"bsecret".to_string()));
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/secret pw"),
        CommandOutcome::Handled
    );
    // After a restart only the commands of `init` exist again.
    assert_eq!(
        fail_by(&host, "a", CommandSender::Console, "/panic").await,
        CommandOutcome::Handled
    );
    wait_status(&host, "a", LONG, |s| *s == Status::Running).await;
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/hello"),
        CommandOutcome::NotOurs
    );
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), "/echo z"),
        CommandOutcome::Handled
    );
}

/// Imports with host state: boss bars (hidden when the instance ends),
/// timers, password hashing on the host, `/data` read-write and `/config`
/// read-only, nothing else of the host's file system.
#[tokio::test(flavor = "multi_thread")]
async fn imports_bars_timers_crypto_files() {
    let env = Env::new("imports");
    env.plugin("imp", "test", "");
    env.config_file("imp", "config.yml", "report: 1\n");
    let (host, bridge) = start(env.host_config("")).await;
    host.player_joined(player(1, "a", None));
    let ask = |line: &'static str| {
        let before = bridge.messages(1).len();
        assert_eq!(
            host.dispatch_command(CommandSender::Player(1), line),
            CommandOutcome::Handled
        );
        let b = bridge.clone();
        async move {
            wait_for(line, LONG, || b.messages(1).len() > before).await;
            b.messages(1)[before].clone()
        }
    };
    use pumbo_host::{BossbarCommand, PlayerCommand};
    assert_eq!(ask("/bar").await, "bar ok");
    let bars: Vec<BossbarCommand> = bridge
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(_, c)| match c {
            PlayerCommand::Bossbar(b) => Some(b.clone()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(bars.as_slice(), [BossbarCommand::Show { .. }, BossbarCommand::Progress { progress, .. }, BossbarCommand::Hide { .. }] if *progress == 0.5),
        "{bars:?}"
    );

    let t = ask("/timer 50").await;
    let id = t.trim_start_matches("timer ").to_string();
    wait_for("timer fired", LONG, || {
        bridge.messages(1).contains(&format!("fired {id}"))
    })
    .await;
    let every = ask("/every 50")
        .await
        .trim_start_matches("timer ")
        .to_string();
    wait_for("three ticks", LONG, || {
        bridge
            .messages(1)
            .iter()
            .filter(|m| **m == format!("fired {every}"))
            .count()
            >= 3
    })
    .await;
    assert_eq!(
        host.dispatch_command(CommandSender::Player(1), &format!("/cancel {every}")),
        CommandOutcome::Handled
    );
    wait_for("cancelled", LONG, || {
        bridge.messages(1).contains(&"cancelled".to_string())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let n = bridge
        .messages(1)
        .iter()
        .filter(|m| **m == format!("fired {every}"))
        .count();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        bridge
            .messages(1)
            .iter()
            .filter(|m| **m == format!("fired {every}"))
            .count(),
        n
    );

    assert_eq!(ask("/hash s3cret").await, "hash true false");
    assert_eq!(
        ask("/file a.txt hello").await,
        "file true hello ro=true outside=true"
    );
    assert!(env.plugins().join("data/imp/a.txt").exists());

    // A bar left shown is hidden when the instance ends.
    assert_eq!(ask("/bar keep").await, "bar ok");
    let hides =
        || bridge.count(|c| matches!(c, PlayerCommand::Bossbar(BossbarCommand::Hide { .. })));
    let before = hides();
    assert_eq!(
        host.dispatch_command(CommandSender::Console, "/panic"),
        CommandOutcome::Handled
    );
    wait_for("bar hidden", LONG, || hides() > before).await;
}
