//! What the proxy finds out about its servers and what it does with it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::{Log, Shown, message, module};
use pumbo_core::engine::EngineRef;
use pumbo_protocol::types::WriteExt;
use pumbo_protocol::{Direction, PacketKind, Phase, ProtocolVersion};
use pumbo_prox::config::Config;
use pumbo_prox::detect::{self, Timing};
use pumbo_prox::server::{Proxy, Runtime};
use pumbo_testclient::{JoinOptions, Player};

/// A server without `protocol` takes every listed client version, each in
/// its own version: nothing translates.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_a_protocol_takes_every_listed_version() {
    let (lobby, log) = common::backend().await;
    let cfg = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         servers:\n  lobby: {{ address: \"{lobby}\" }}\nrouting:\n  try: [lobby]\n"
    );
    let (proxy, addr) = common::start_proxy(&cfg).await;
    for (protocol, name) in [(776, "Older"), (777, "Newer")] {
        let p = Player::join(addr, module(protocol), JoinOptions::new(name))
            .await
            .unwrap();
        assert_eq!(p.logins[0].dimension, "minecraft:overworld", "{name}");
        p.close().await;
    }
    assert_eq!(*log.logins.lock().unwrap(), [776, 777]);
    proxy.stop();
}

/// A hang guard only: every wait below ends on an event.
const WAIT: Duration = Duration::from_secs(15);

/// Times that never end a test early: the start waits for the first round
/// and a ping for its answer.
fn timing() -> Timing {
    Timing {
        ping_timeout: WAIT,
        start_wait: WAIT,
        ..Timing::default()
    }
}

/// A proxy (no listener) with these servers, each `name: { address, rest }`
/// and tried in this order, and `extra` at the end of the config.
fn proxy(servers: &[(&str, SocketAddr, &str)], extra: &str) -> Arc<Proxy> {
    Proxy::new(Config::parse(&config(servers, extra)).unwrap(), None).unwrap()
}

fn config(servers: &[(&str, SocketAddr, &str)], extra: &str) -> String {
    let list: String = servers
        .iter()
        .map(|(name, addr, rest)| format!("  {name}: {{ address: \"{addr}\"{rest} }}\n"))
        .collect();
    format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         servers:\n{list}routing:\n  try: [{}]\n\
         limits:\n  connections-per-ip-per-second: 100000\n  concurrent-per-ip: 100000\n{extra}",
        servers.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
    )
}

/// The protocol of each server in the runtime, by name.
fn protocols(proxy: &Proxy) -> Vec<(String, Option<i32>)> {
    proxy
        .runtime()
        .backends
        .iter()
        .map(|b| (b.name.clone(), b.protocol.map(|p| p.0)))
        .collect()
}

/// A scripted server of version `protocol` that answers status pings.
async fn of(protocol: i32) -> (SocketAddr, Arc<Log>, Arc<Shown>) {
    common::backend_as(Shown {
        protocol: Some(protocol),
        ..Shown::default()
    })
    .await
}

fn pings(log: &Log) -> Vec<i32> {
    log.pings.lock().unwrap().clone()
}

/// Waits until `cond` holds of the runtime, at most [`WAIT`].
async fn runtime_until(proxy: &Proxy, cond: impl Fn(&Runtime) -> bool) {
    let mut changes = proxy.runtime_changes();
    tokio::time::timeout(WAIT, changes.wait_for(|rt| cond(rt)))
        .await
        .expect("the runtime never got there")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn servers_are_asked_for_their_protocol_at_start() {
    let (old, old_log, _) = of(776).await;
    let (new, new_log, _) = of(777).await;
    let proxy = proxy(&[("old", old, ""), ("new", new, "")], "");
    detect::start_with(&proxy, timing()).await;
    let want = [
        ("new".to_string(), Some(777)),
        ("old".to_string(), Some(776)),
    ];
    assert_eq!(protocols(&proxy), want);
    assert_eq!((pings(&old_log), pings(&new_log)), (vec![-1], vec![-1]));
    proxy.stop();
}

/// The start does not wait for a server that never answers: what came
/// in by then is in the runtime.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_answers_count_when_one_server_stays_silent() {
    let (old, _, _) = of(776).await;
    let (mute, _, _) = common::backend_as(Shown {
        protocol: Some(777),
        mute: true,
        ..Shown::default()
    })
    .await;
    let proxy = proxy(&[("old", old, ""), ("mute", mute, "")], "");
    let timing = Timing {
        start_wait: Duration::from_secs(3),
        ping_timeout: Duration::from_secs(60),
        ..Timing::default()
    };
    tokio::time::timeout(WAIT, detect::start_with(&proxy, timing))
        .await
        .unwrap();
    let want = [("mute".to_string(), None), ("old".to_string(), Some(776))];
    assert_eq!(protocols(&proxy), want);
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_entry_loses_to_the_answer() {
    let (lobby, log, _) = of(776).await;
    let proxy = proxy(&[("lobby", lobby, ", protocol: 777")], "");
    detect::start_with(&proxy, timing()).await;
    assert_eq!(protocols(&proxy), [("lobby".to_string(), Some(776))]);
    assert_eq!(pings(&log), [777]);
    proxy.stop();
}

/// A burst of wakes inside the gap asks nobody; with no gap, a wake is a
/// round. (Whether the gap holds is pinned by `wakes_in_the_gap_wait`.)
#[tokio::test(flavor = "multi_thread")]
async fn wakes_in_a_row_are_one_round() {
    for (gap, want) in [(Duration::from_secs(60), 1), (Duration::ZERO, 2)] {
        let (lobby, log, _) = of(777).await;
        let proxy = proxy(&[("lobby", lobby, "")], "");
        let timing = Timing {
            wake_gap: gap,
            ..timing()
        };
        detect::start_with(&proxy, timing).await;
        let wakes = if want == 1 { 10 } else { 1 };
        for _ in 0..wakes {
            proxy.detect.wake();
        }
        // A change the detector works out after the wakes: once it is in
        // the runtime, the wakes were handled.
        let rt = proxy.runtime();
        let paper = EngineRef {
            name: "paper".into(),
            version: None,
        };
        proxy.detect.bridge_hello(&rt, "lobby", Some(paper.clone()));
        runtime_until(&proxy, |rt| rt.backends[0].engine.as_ref() == Some(&paper)).await;
        // A recheck does not wait for a round, so the round of the wake
        // is waited for on its own.
        let asked = tokio::time::timeout(WAIT, async {
            while pings(&log).len() < want {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        asked.await.expect("no round after the wake");
        assert_eq!(pings(&log).len(), want, "{gap:?}");
        proxy.stop();
    }
}

/// An answer is in the runtime as it comes: a server that never answers
/// holds up nobody else's.
#[tokio::test(flavor = "multi_thread")]
async fn a_round_applies_each_answer_as_it_comes() {
    let (old, _, _) = of(776).await;
    let (mute, _, _) = common::backend_as(Shown {
        protocol: Some(777),
        mute: true,
        ..Shown::default()
    })
    .await;
    let proxy = proxy(&[("old", old, ""), ("mute", mute, "")], "");
    let timing = Timing {
        start_wait: Duration::ZERO,
        ping_timeout: Duration::from_secs(60),
        ..Timing::default()
    };
    detect::start_with(&proxy, timing).await;
    let old = |rt: &Runtime| {
        rt.backends
            .iter()
            .any(|b| b.protocol.map(|p| p.0) == Some(776))
    };
    runtime_until(&proxy, old).await;
    proxy.stop();
}

/// The detector never calls into the bridge, which calls it while holding
/// its own state (step 10).
#[test]
fn detection_never_names_the_bridge() {
    for file in [
        include_str!("../src/detect/mod.rs"),
        include_str!("../src/detect/task.rs"),
    ] {
        assert!(!file.contains("crate::bridge"));
    }
}

/// A proxy that takes players, with the detector started.
async fn serving(cfg: &str, timing: Timing) -> (Arc<Proxy>, SocketAddr) {
    let (proxy, addr) = common::start_proxy(cfg).await;
    detect::start_with(&proxy, timing).await;
    (proxy, addr)
}

/// Waits until `log` took more than `n` connections, at most [`WAIT`].
async fn accepted_more(log: &Log, n: usize) {
    tokio::time::timeout(WAIT, async {
        while log.accepts.load(Ordering::SeqCst) <= n {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("no ping came");
}

/// One more round of pings, and the one before it handled: rounds run one
/// after another, so once the next round reached the server the last one
/// is in the facts and the runtime.
async fn next_round(proxy: &Proxy, log: &Log) {
    let n = log.accepts.load(Ordering::SeqCst);
    proxy.detect.wake();
    accepted_more(log, n).await;
}

/// A server that runs several versions confirms the version it is asked
/// with, so its entry stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_confirms_its_entry_keeps_it() {
    let (lobby, log, _) = common::backend_as(Shown {
        protocol: Some(776),
        mirrors: true,
        ..Shown::default()
    })
    .await;
    let proxy = proxy(&[("lobby", lobby, ", protocol: 775")], "");
    detect::start_with(&proxy, timing()).await;
    assert_eq!(protocols(&proxy), [("lobby".to_string(), Some(775))]);
    assert_eq!(pings(&log), [775]);
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_answer_changes_nothing() {
    let (lobby, log) = common::backend().await;
    let (down, _, _) = common::backend_as(Shown {
        up: AtomicBool::new(false),
        ..Shown::default()
    })
    .await;
    let cfg = config(&[("lobby", lobby, ""), ("down", down, "")], "");
    let (proxy, addr) = serving(&cfg, timing()).await;
    let want = [("down".to_string(), None), ("lobby".to_string(), None)];
    assert_eq!(protocols(&proxy), want);
    for (protocol, name) in [(776, "Older"), (777, "Newer")] {
        let p = Player::join(addr, module(protocol), JoinOptions::new(name))
            .await
            .unwrap();
        assert_eq!(p.logins[0].dimension, "minecraft:overworld", "{name}");
        p.close().await;
    }
    assert_eq!(*log.logins.lock().unwrap(), [776, 777]);
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_found_later_gets_its_protocol() {
    let (lobby, log, shown) = common::backend_as(Shown {
        protocol: Some(776),
        up: AtomicBool::new(false),
        ..Shown::default()
    })
    .await;
    let proxy = proxy(&[("lobby", lobby, "")], "");
    let timing = Timing {
        wake_gap: Duration::ZERO,
        ..timing()
    };
    detect::start_with(&proxy, timing).await;
    assert_eq!(protocols(&proxy), [("lobby".to_string(), None)]);
    assert_eq!(log.accepts.load(Ordering::SeqCst), 1);
    shown.up.store(true, Ordering::SeqCst);
    proxy.detect.wake();
    runtime_until(&proxy, |rt| {
        rt.backends[0].protocol.map(|p| p.0) == Some(776)
    })
    .await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_stops_answering_keeps_its_protocol() {
    let (lobby, log, shown) = of(776).await;
    let proxy = proxy(&[("lobby", lobby, "")], "");
    let timing = Timing {
        wake_gap: Duration::ZERO,
        ..timing()
    };
    detect::start_with(&proxy, timing).await;
    let rt = proxy.runtime();
    assert_eq!(protocols(&proxy), [("lobby".to_string(), Some(776))]);
    shown.up.store(false, Ordering::SeqCst);
    next_round(&proxy, &log).await;
    next_round(&proxy, &log).await;
    assert!(Arc::ptr_eq(&rt, &proxy.runtime()));
    // Silent now: no answer to compare with.
    assert_eq!(proxy.detect.last_answer(&rt, "lobby"), None);
    proxy.stop();
}

/// The answer to the old entry's question does not count for the new
/// entry: a server that confirmed 775 is unknown under `auto` until it
/// answers that question.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_entry_does_not_reuse_the_old_answer() {
    let (lobby, log, shown) = common::backend_as(Shown {
        protocol: Some(776),
        mirrors: true,
        ..Shown::default()
    })
    .await;
    let servers = |rest| config(&[("lobby", lobby, rest)], "");
    let path = file("entry", &servers(", protocol: 775"));
    let proxy = Proxy::new(
        Config::parse(&servers(", protocol: 775")).unwrap(),
        Some(path.clone()),
    )
    .unwrap();
    let timing = Timing {
        wake_gap: Duration::ZERO,
        ..timing()
    };
    detect::start_with(&proxy, timing).await;
    assert_eq!(protocols(&proxy), [("lobby".to_string(), Some(775))]);
    shown.up.store(false, Ordering::SeqCst);
    std::fs::write(&path, servers("")).unwrap();
    let n = log.accepts.load(Ordering::SeqCst);
    proxy.reload().unwrap();
    accepted_more(&log, n).await;
    next_round(&proxy, &log).await;
    assert_eq!(protocols(&proxy), [("lobby".to_string(), None)]);
    shown.up.store(true, Ordering::SeqCst);
    proxy.detect.wake();
    runtime_until(&proxy, |rt| {
        rt.backends[0].protocol.map(|p| p.0) == Some(776)
    })
    .await;
    assert_eq!(pings(&log).last(), Some(&-1));
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn protocol_any_and_ping_false_ask_nobody() {
    let (any, any_log, _) = of(777).await;
    let proxy = self::proxy(&[("any", any, ", protocol: any")], "");
    detect::start_with(&proxy, timing()).await;
    proxy.stop();
    let (off, off_log, _) = of(777).await;
    let quiet = self::proxy(&[("off", off, "")], "detection:\n  ping: false\n");
    detect::start_with(&quiet, timing()).await;
    quiet.stop();
    assert_eq!((pings(&any_log), pings(&off_log)), (vec![], vec![]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reload_asks_the_new_server() {
    let (lobby, _, _) = of(777).await;
    let (games, games_log, _) = of(776).await;
    let one = config(&[("lobby", lobby, "")], "");
    let path = file("reload", &one);
    let (proxy, _) = common::start_proxy_at(&one, Some(path.clone())).await;
    let timing = Timing {
        wake_gap: Duration::ZERO,
        ..timing()
    };
    detect::start_with(&proxy, timing).await;
    std::fs::write(
        &path,
        config(&[("lobby", lobby, ""), ("games", games, "")], ""),
    )
    .unwrap();
    proxy.reload().unwrap();
    runtime_until(&proxy, |rt| {
        rt.backends
            .iter()
            .any(|b| b.name == "games" && b.protocol.map(|p| p.0) == Some(776))
    })
    .await;
    assert_eq!(pings(&games_log), [-1]);
    proxy.stop();
}

/// The config file in a fresh directory of this test.
fn file(tag: &str, text: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("prox-detection-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pumboprox.yml");
    std::fs::write(&path, text).unwrap();
    path
}

// ------------------------------------------- a network of 26.2 and 26.3

const NO_SERVER: &str = "No server is available right now.";

/// `old` on 26.2 and `new` on 26.3, both found by their status answers,
/// tried in that order; the proxy takes players.
async fn network() -> (Arc<Proxy>, SocketAddr, [(Arc<Log>, Arc<Shown>); 2]) {
    let (old, old_log, old_shown) = of(776).await;
    let (new, new_log, new_shown) = of(777).await;
    let cfg = config(&[("old", old, ""), ("new", new, "")], "");
    let (proxy, addr) = serving(&cfg, timing()).await;
    let want = [
        ("new".to_string(), Some(777)),
        ("old".to_string(), Some(776)),
    ];
    assert_eq!(protocols(&proxy), want);
    (proxy, addr, [(old_log, old_shown), (new_log, new_shown)])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_26_3_client_never_lands_on_the_26_2_server() {
    let (proxy, addr, [(old, _), (new, _)]) = network().await;
    for n in 0..3 {
        let name = format!("New{n}");
        let p = Player::join(addr, module(777), JoinOptions::new(&name))
            .await
            .unwrap();
        assert_eq!(p.logins[0].dimension, "minecraft:overworld", "{name}");
        p.close().await;
    }
    let p = Player::join(addr, module(776), JoinOptions::new("Old"))
        .await
        .unwrap();
    assert_eq!(p.logins[0].dimension, "minecraft:overworld");
    p.close().await;
    assert_eq!(*old.logins.lock().unwrap(), [776]);
    assert_eq!(*new.logins.lock().unwrap(), [777, 777, 777]);
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_26_3_client_waits_in_the_pumbox_while_its_server_is_down() {
    let (proxy, addr, [(old, _), (_, new)]) = network().await;
    new.up.store(false, Ordering::SeqCst);
    let mut p = Player::join(addr, module(777), JoinOptions::new("Waiter"))
        .await
        .unwrap();
    assert_eq!(p.logins[0].dimension, "pumbo:virtual");
    assert!(message(&mut p, NO_SERVER).await, "{:?}", p.messages);
    assert!(p.disconnect.is_none(), "{:?}", p.disconnect);
    assert!(!old.logins.lock().unwrap().contains(&777));
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_no_found_server_takes_is_refused_with_the_version_text() {
    let (old, _, _) = of(776).await;
    let (proxy, addr) = serving(&config(&[("old", old, "")], ""), timing()).await;
    let err = match Player::join(addr, module(777), JoinOptions::new("Newer")).await {
        Err(e) => e.to_string(),
        Ok(p) => panic!("Newer joined: {:?}", p.logins),
    };
    assert!(err.starts_with("refused:"), "{err}");
    assert!(
        err.contains("no server for Minecraft 26.3. Please join with 26.2."),
        "{err}"
    );
    proxy.stop();
}

/// The first player after a start, on a server that shows neither its
/// version nor its engine: Pumpkin is assumed, so the empty trail of
/// Pumpkin's bug reaches the client repaired.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_player_after_a_restart_gets_the_repair() {
    let trail = pumbo_data::tables(ProtocolVersion::V777)
        .unwrap()
        .registry("particle_type")
        .unwrap()
        .id("trail")
        .unwrap();
    let mut empty = Vec::new();
    empty.put_varint(i32::try_from(trail).unwrap());
    empty.put_bool(false);
    empty.put_bool(false);
    [10.5, 64.5, -3.5].iter().for_each(|v| empty.put_f64(*v));
    (0..6).for_each(|_| empty.put_f32(0.0));
    empty.put_varint(1);
    empty.put_varint(0);
    let id = module(777)
        .packet_id(
            Phase::Play,
            Direction::Clientbound,
            PacketKind::LevelParticles,
        )
        .unwrap();
    let (lobby, log, _) = common::backend_as(Shown {
        play: vec![(id, empty)],
        ..Shown::default()
    })
    .await;
    let (proxy, addr) = serving(&config(&[("lobby", lobby, "")], ""), timing()).await;
    assert_eq!(pings(&log), [-1]);
    let fixed = || proxy.metrics.fixed_trails.load(Ordering::Relaxed);
    let mut p = Player::join(addr, module(777), JoinOptions::new("First"))
        .await
        .unwrap();
    assert!(p.pump(WAIT, |_| fixed() == 1).await.unwrap(), "no repair");
    p.close().await;
    proxy.stop();
}
