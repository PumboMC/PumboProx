//! How the proxy hands a player's identity to each server: the forwarding
//! section, its secret and the rule for the mode without a check.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::hmac;
use common::{module, secret_file, start_proxy_at, toml_path};
use pumbo_protocol::frame::FrameConfig;
use pumbo_protocol::packets::login::{CustomQuery, CustomQueryAnswer, LoginStart};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::packets::{self, Ctx, Packet};
use pumbo_protocol::{Direction, Phase, VersionModule};
use pumbo_prox::config::Config;
use pumbo_prox::conn::Conn;
use pumbo_prox::server::{Proxy, Runtime};
use pumbo_testclient::{JoinOptions, Player, SessionOptions};
use tokio::net::{TcpListener, TcpStream};

// ---------------------------------------------------------------- server

/// What a [`checking_backend`] saw.
#[derive(Debug, Default)]
struct Seen {
    /// Names whose answer carried a signature made with this server's secret.
    verified: Vec<String>,
    /// Answers signed with another secret.
    bad_signature: usize,
    /// Queries the proxy answered "not understood".
    unanswered: usize,
    /// Logins of a server that asks nothing.
    plain: usize,
}

/// A server that checks the identity with `secret` (or asks nothing with
/// `None`), records what it saw and closes the connection: for the proxy
/// that is a server that is down, so a join goes on to the next one.
async fn checking_backend(secret: Option<String>) -> (SocketAddr, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let s = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (secret, seen) = (secret.clone(), s.clone());
            tokio::spawn(async move {
                let _ = check(stream, secret.as_deref(), &seen).await;
            });
        }
    });
    (addr, seen)
}

async fn check(stream: TcpStream, secret: Option<&str>, seen: &Mutex<Seen>) -> Result<(), String> {
    let e = |e: pumbo_prox::conn::ConnError| e.to_string();
    let mut c = Conn::new(
        Box::pin(stream),
        FrameConfig::from_client(),
        FrameConfig::from_backend(),
    );
    let (f, _) = c.read_frame().await.map_err(e)?;
    let hs: Intention = decode(&*module(777), &f.payload);
    let m = module(hs.protocol);
    let (f, _) = c.read_frame().await.map_err(e)?;
    let start: LoginStart = decode(&*m, &f.payload);
    let Some(secret) = secret else {
        seen.lock().unwrap().plain += 1;
        return Ok(());
    };
    let query = CustomQuery {
        message_id: 1,
        channel: "velocity:player_info".into(),
        data: vec![4],
    };
    let id = m
        .packet_id(Phase::Login, Direction::Clientbound, CustomQuery::KIND)
        .unwrap();
    let payload = packets::encode(&query, &Ctx::new(&*m, Direction::Clientbound)).unwrap();
    c.queue(id, &payload).unwrap();
    c.flush().await.map_err(e)?;
    let (f, _) = c.read_frame().await.map_err(e)?;
    let answer: CustomQueryAnswer = decode(&*m, &f.payload);
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut seen = seen.lock().unwrap();
    match answer.data.as_deref().and_then(|d| d.split_at_checked(32)) {
        None => seen.unanswered += 1,
        Some((tag, rest)) if hmac::verify(&key, rest, tag).is_ok() => {
            seen.verified.push(start.name)
        }
        Some(_) => seen.bad_signature += 1,
    }
    Ok(())
}

fn decode<P: Packet>(m: &dyn VersionModule, payload: &[u8]) -> P {
    packets::decode(payload, &Ctx::new(m, Direction::Serverbound)).unwrap()
}

/// 32 random hex digits: every test has its own secrets.
fn random_secret() -> String {
    let mut bytes = [0u8; 16];
    aws_lc_rs::rand::fill(&mut bytes).unwrap();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A proxy without the Pumbox: after the last server the player is told
/// that none is available, so one join visits every server of `routing.try`.
fn network(forwarding: &str, servers: &[(&str, SocketAddr, &str)]) -> String {
    let entries: String = servers
        .iter()
        .map(|(name, addr, extra)| {
            format!("  {name}: {{ address: \"{addr}\", protocol: 777{extra} }}\n")
        })
        .collect();
    let order: Vec<&str> = servers.iter().map(|(name, ..)| *name).collect();
    format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\n\
         forwarding:\n{forwarding}servers:\n{entries}routing:\n  try: [{}]\n\
         pumbox:\n  enabled: false\n",
        order.join(", ")
    )
}

/// `forwarding` lines of a modern section with a secret file.
fn modern(file: &Path) -> String {
    format!("  mode: modern\n  secret-file: \"{}\"\n", toml_path(file))
}

/// One join of Steve; it ends when no server is left.
async fn join(addr: SocketAddr) {
    let opts = SessionOptions {
        name: "Steve".into(),
        script: false,
        idle: Duration::from_secs(1),
        ..SessionOptions::default()
    };
    let run = pumbo_testclient::run(addr, module(777), &opts);
    tokio::time::timeout(Duration::from_secs(15), run)
        .await
        .expect("the join ended")
        .unwrap();
}

/// A proxy started from `cfg`, written next to `secret` so that `reload`
/// reads it again.
async fn start_in_file(secret: &Path, cfg: &str) -> (Arc<Proxy>, SocketAddr) {
    let file = secret.with_file_name("pumboprox.yml");
    std::fs::write(&file, cfg).unwrap();
    start_proxy_at(cfg, Some(file)).await
}

// ---------------------------------------------------------------- today

/// The forwarding section signs the login to every server with its secret.
#[tokio::test(flavor = "multi_thread")]
async fn one_forwarding_section_serves_every_server() {
    let secret = random_secret();
    let file = secret_file("fp-one", &secret);
    let (a, seen_a) = checking_backend(Some(secret.clone())).await;
    let (b, seen_b) = checking_backend(Some(secret)).await;
    let cfg = network(&modern(&file), &[("a", a, ""), ("b", b, "")]);
    let (_proxy, addr) = start_proxy_at(&cfg, None).await;
    join(addr).await;
    for seen in [seen_a, seen_b] {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.verified, ["Steve"], "{seen:?}");
        assert_eq!((seen.bad_signature, seen.unanswered), (0, 0), "{seen:?}");
    }
}

/// `mode: none` takes no server off this machine; a mode with a check does.
#[test]
fn none_is_refused_for_a_server_off_loopback() {
    let cfg = |mode: &str| {
        let missing = std::env::temp_dir().join(format!("pumbo-fp-none-{}", random_secret()));
        Config::parse(&format!(
            "forwarding:\n  mode: {mode}\n  secret-file: \"{}\"\n\
             servers:\n  lobby: {{ address: \"10.0.0.5:25701\" }}\n",
            toml_path(&missing)
        ))
        .unwrap()
    };
    let err = Runtime::build(cfg("none")).unwrap_err();
    assert!(err.contains("server lobby"), "{err}");
    assert!(err.contains("\"none\""), "{err}");
    let mut modern = cfg("modern");
    modern.check_only = true;
    Runtime::build(modern).unwrap();
}

// ---------------------------------------------------------------- fixes

/// A change of the server list (a managed server created, started or
/// gone) keeps the secret of the last start or reload.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_list_change_keeps_the_secret() {
    let (first, second) = (random_secret(), random_secret());
    let file = secret_file("fp-refresh", &first);
    let (a, seen) = checking_backend(Some(first)).await;
    let cfg = network(&modern(&file), &[("a", a, "")]);
    let (proxy, addr) = start_in_file(&file, &cfg).await;
    std::fs::write(&file, &second).unwrap();
    proxy.refresh().unwrap();
    join(addr).await;
    assert_eq!(seen.lock().unwrap().verified, ["Steve"]);
    proxy.reload().unwrap();
    join(addr).await;
    let seen = seen.lock().unwrap();
    assert_eq!(
        (seen.verified.len(), seen.bad_signature),
        (1, 1),
        "{seen:?}"
    );
}

/// A change of the server list does not make a new secret for a file
/// that is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_list_change_makes_no_secret_file() {
    let file = secret_file("fp-no-file", &random_secret());
    let (a, _) = checking_backend(None).await;
    let cfg = network(&modern(&file), &[("a", a, "")]);
    let (proxy, _) = start_in_file(&file, &cfg).await;
    std::fs::remove_file(&file).unwrap();
    proxy.refresh().unwrap();
    assert!(!file.exists());
}

/// A server on the mode without a check is resolved when the runtime is
/// built and keeps the addresses that were checked, also when given as an
/// IP address.
#[test]
fn a_named_local_server_keeps_its_checked_addresses() {
    let build = |address: &str| {
        Runtime::build(
            Config::parse(&format!(
                "forwarding:\n  mode: none\nservers:\n  lobby: {{ address: \"{address}\" }}\n"
            ))
            .unwrap(),
        )
    };
    let named = build("localhost:25701").unwrap();
    let addrs = named.local_addresses_of("lobby").unwrap();
    assert!(!addrs.is_empty());
    assert!(
        addrs
            .iter()
            .all(|a| a.ip().is_loopback() && a.port() == 25701),
        "{addrs:?}"
    );
    let literal: SocketAddr = "127.0.0.1:25701".parse().unwrap();
    for address in ["127.0.0.1:25701", "[127.0.0.1]:25701"] {
        let rt = build(address).unwrap();
        assert_eq!(
            rt.local_addresses_of("lobby"),
            Some(&[literal][..]),
            "{address}"
        );
    }
    let err = build("nowhere.invalid:25701").unwrap_err();
    assert!(err.contains("server lobby"), "{err}");
    assert!(err.contains("nowhere.invalid does not resolve"), "{err}");
}

/// A server named `localhost` on the mode without a check takes players.
#[tokio::test(flavor = "multi_thread")]
async fn a_player_joins_a_server_named_localhost() {
    let (lobby, _) = common::backend().await;
    let cfg = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         servers:\n  lobby: {{ address: \"localhost:{}\" }}\nrouting:\n  try: [lobby]\n",
        lobby.port()
    );
    let (_proxy, addr) = start_proxy_at(&cfg, None).await;
    let join = Player::join(addr, module(777), JoinOptions::new("Steve"));
    let p = tokio::time::timeout(Duration::from_secs(15), join)
        .await
        .expect("the join ended")
        .unwrap();
    assert_eq!(p.logins[0].dimension, "minecraft:overworld");
    p.close().await;
}

// ---------------------------------------------------------------- profiles

/// `forwarding-profiles` with one profile `second` reading `file`.
fn second(file: &Path) -> String {
    format!(
        "forwarding-profiles:\n  second:\n    secret-file: \"{}\"\n",
        toml_path(file)
    )
}

/// Two servers, each checking its own secret: `a` the default one, `b` the
/// one of `second`, or of the default profile when `b_names` is false.
async fn two_profiles(b_names: bool) -> (Arc<Mutex<Seen>>, Arc<Mutex<Seen>>) {
    let (first, other) = (random_secret(), random_secret());
    // Both tests of this pair run at once: folders of their own.
    let (file_a, file_b) = (
        secret_file(&random_secret(), &first),
        secret_file(&random_secret(), &other),
    );
    let (a, seen_a) = checking_backend(Some(first)).await;
    let (b, seen_b) = checking_backend(Some(other)).await;
    let extra = if b_names { ", forwarding: second" } else { "" };
    let cfg = network(&modern(&file_a), &[("a", a, ""), ("b", b, extra)]) + &second(&file_b);
    let (_proxy, addr) = start_proxy_at(&cfg, None).await;
    join(addr).await;
    (seen_a, seen_b)
}

/// Each server gets the login signed with the secret of its profile.
#[tokio::test(flavor = "multi_thread")]
async fn each_server_is_handed_its_profiles_secret() {
    let (a, b) = two_profiles(true).await;
    for seen in [a, b] {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.verified, ["Steve"], "{seen:?}");
        assert_eq!((seen.bad_signature, seen.unanswered), (0, 0), "{seen:?}");
    }
}

/// A server without the key gets the default profile, never another one.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_of_one_profile_does_not_open_another() {
    let (_, b) = two_profiles(false).await;
    let seen = b.lock().unwrap();
    assert!(seen.verified.is_empty(), "{seen:?}");
    assert_eq!((seen.bad_signature, seen.unanswered), (1, 0), "{seen:?}");
}

/// A server on `none` takes the player although the network forwards.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_on_none_takes_the_player_without_asking() {
    let (lobby, _) = common::backend().await;
    let file = secret_file("fp-on-none", &random_secret());
    let cfg = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n{}\
         servers:\n  lobby: {{ address: \"{lobby}\", forwarding: none }}\nrouting:\n  try: [lobby]\n",
        modern(&file)
    );
    let (_proxy, addr) = start_proxy_at(&cfg, None).await;
    let join = Player::join(addr, module(777), JoinOptions::new("Steve"));
    let p = tokio::time::timeout(Duration::from_secs(15), join)
        .await
        .expect("the join ended")
        .unwrap();
    assert_eq!(p.logins[0].dimension, "minecraft:overworld");
    p.close().await;
}

/// The rule for the mode without a check holds per server.
#[test]
fn none_is_refused_per_server_off_loopback() {
    let build = |extra: &str| {
        let missing = std::env::temp_dir().join(format!("pumbo-fp-per-{}", random_secret()));
        let mut cfg = Config::parse(&format!(
            "forwarding:\n  mode: modern\n  secret-file: \"{}\"\n\
             servers:\n  x: {{ address: \"10.0.0.5:25701\"{extra} }}\n",
            toml_path(&missing)
        ))
        .unwrap();
        cfg.check_only = true;
        Runtime::build(cfg)
    };
    let err = build(", forwarding: none").unwrap_err();
    assert!(
        err.contains("server x") && err.contains("\"none\""),
        "{err}"
    );
    build("").unwrap();
}

/// A reload that names a profile for a server moves its logins there.
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_moves_a_server_to_another_profile() {
    let (first, other) = (random_secret(), random_secret());
    let file = secret_file("fp-move", &first);
    let file_b = secret_file("fp-move-b", &other);
    let (b, seen) = checking_backend(Some(other)).await;
    let cfg = network(&modern(&file), &[("b", b, "")]) + &second(&file_b);
    let (proxy, addr) = start_in_file(&file, &cfg).await;
    join(addr).await;
    assert_eq!(seen.lock().unwrap().bad_signature, 1);
    let moved = network(&modern(&file), &[("b", b, ", forwarding: second")]) + &second(&file_b);
    std::fs::write(file.with_file_name("pumboprox.yml"), moved).unwrap();
    proxy.reload().unwrap();
    join(addr).await;
    assert_eq!(seen.lock().unwrap().verified, ["Steve"]);
}

// ---------------------------------------------------------------- secrets

/// The text of a forwarding secret leaves its type only where a server's
/// own config is written.
#[test]
fn only_server_files_read_a_secret() {
    fn walk(dir: &Path, pattern: &str, hits: &mut Vec<String>, root: &Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, pattern, hits, root);
            } else if path.extension().is_some_and(|e| e == "rs")
                && std::fs::read_to_string(&path).unwrap().contains(pattern)
            {
                let rel = path.strip_prefix(root).unwrap();
                hits.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let files_with = |pattern: &str| {
        let mut hits = Vec::new();
        for entry in std::fs::read_dir(crates).unwrap() {
            let src = entry.unwrap().path().join("src");
            if src.is_dir() {
                walk(&src, pattern, &mut hits, crates);
            }
        }
        hits.sort();
        hits
    };
    // The managed servers' copy: read where Pumpkin's file is written, and
    // in the test of what the proxy hands over.
    assert_eq!(
        files_with(".secret()"),
        [
            "pumbo-engines/src/pumpkin/source.rs",
            "pumbo-prox/src/servers/mod.rs"
        ]
    );
    let hits = files_with(".expose(");
    assert_eq!(
        hits,
        [
            "pumbo-core/src/forwarding.rs",
            "pumbo-prox/src/servers/mod.rs"
        ]
    );
}

/// After a reload with a new secret, a server the proxy creates gets the
/// secret it signs with; one created before keeps its file.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_hands_the_manager_the_new_secret() {
    const TAG: &str = "0.2.0+26.3-26.51";
    let (first, second) = (random_secret(), random_secret());
    let file = secret_file("fp-manager", &first);
    let dir = file.parent().unwrap().to_path_buf();
    // `create` needs only the release's file to exist; nothing starts.
    let version = dir.join("versions/pumpkin").join(TAG);
    std::fs::create_dir_all(&version).unwrap();
    std::fs::write(version.join("pumpkin"), "").unwrap();
    let cfg = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n{}\
         managed-servers:\n  enabled: true\n  dir: \"{d}/servers\"\n  versions-dir: \"{d}/versions\"\n  \
         ports: {}\n  templates:\n    default: {{ autostart: false }}\n",
        modern(&file),
        common::ephemeral_ports(),
        d = toml_path(&dir),
    );
    let (proxy, _) = start_in_file(&file, &cfg).await;
    pumbo_prox::servers::start(&proxy).unwrap();
    let create = |name: &str| {
        let rt = proxy.runtime();
        let line = format!("prox servers new {name} {TAG}");
        pumbo_prox::commands::run(&proxy, &rt, &pumbo_prox::commands::Source::Console, &line)
            .unwrap();
    };
    let created = |name: &str| proxy.runtime().backends.iter().any(|b| b.name == name);
    let toml = |name: &str| {
        std::fs::read_to_string(dir.join("servers").join(name).join("pumpkin.toml")).unwrap()
    };
    create("one");
    wait_until("one is created", || created("one")).await;
    std::fs::write(&file, &second).unwrap();
    proxy.reload().unwrap();
    create("two");
    wait_until("two is created", || created("two")).await;
    assert!(toml("one").contains(&format!("secret = \"{first}\"")));
    assert!(toml("two").contains(&format!("secret = \"{second}\"")));
}

/// Waits until `f` holds, failing after 15 s.
async fn wait_until(what: &str, f: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while !f() {
        assert!(tokio::time::Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
