//! Host tests, part A of E5: actors, deadlines, failures, restarts, limits,
//! reload, required gates, HTTP rules and profile patches (plan §4, §7 E5).
//!
//! Load test length: `PUMBO_LOAD_PLAYERS` (default 100) and `PUMBO_LOAD_SECS`
//! (default 5); the plan's run is 500 players for 600 s.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::*;
use pumbo_host::manifest::EventKind;
use pumbo_host::wit::events::{ChatReply, ConnectEvent, PreLoginEvent};
use pumbo_host::{CommandOutcome, CommandSender, ConnectDecision, GateOutcome, PreLogin, Status};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

const LONG: Duration = Duration::from_secs(120);

/// Aborts the test binary when a test hangs: a blocked worker can stall the
/// timers the test waits on, and it keeps the runtime from shutting down
/// after a failed assertion, so the test would never end by itself.
struct Watchdog(Arc<AtomicU8>);

impl Watchdog {
    const DONE: u8 = 1;
    const FAILED: u8 = 2;

    fn new(what: &'static str, after: Duration) -> Watchdog {
        let state = Arc::new(AtomicU8::new(0));
        let s = state.clone();
        std::thread::spawn(move || {
            let mut end = Instant::now() + after;
            let mut failed = false;
            while Instant::now() < end {
                match s.load(Ordering::Relaxed) {
                    Watchdog::DONE => return,
                    Watchdog::FAILED if !failed => {
                        failed = true;
                        end = Instant::now() + Duration::from_secs(5);
                    }
                    _ => {}
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            eprintln!("{what}: no result after {after:?} (or no shutdown after a failure)");
            std::process::abort();
        });
        Watchdog(state)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let state = if std::thread::panicking() {
            Watchdog::FAILED
        } else {
            Watchdog::DONE
        };
        self.0.store(state, Ordering::Relaxed);
    }
}

mod api;
mod lifecycle;
mod limits;
