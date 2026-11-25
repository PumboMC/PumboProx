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
use std::time::Duration;

use common::{Log, Shown, module};
use pumbo_core::engine::EngineRef;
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
