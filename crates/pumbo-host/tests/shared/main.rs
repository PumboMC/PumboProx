//! Host tests, part B of E5: service registry, placeholders, permission
//! provider with contexts, bus, descriptions and `/pumbo`, plugins enabled
//! per server and config overlays (plan §5.8, §6.6, §11 E5).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../pumpkin_model/mod.rs"]
mod pumpkin_model;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::*;
use pumbo_host::manifest::EventKind;
use pumbo_host::wit::events::{ChatReply, ConnectEvent};
use pumbo_host::{CommandOutcome, CommandSender, GateOutcome, Host, HostConfig, Status};

const LONG: Duration = Duration::from_secs(120);

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Sends a command and waits for the first new message starting with `prefix`.
async fn ask(host: &Host, bridge: &FakeBridge, player: u64, line: &str, prefix: &str) -> String {
    let before = bridge.messages(player).len();
    assert_eq!(
        host.dispatch_command(CommandSender::Player(player), line),
        CommandOutcome::Handled,
        "{line}"
    );
    let mut out = None;
    wait_for(line, LONG, || {
        out = bridge
            .messages(player)
            .into_iter()
            .skip(before)
            .find(|m| m.starts_with(prefix));
        out.is_some()
    })
    .await;
    out.unwrap()
}

fn replies(o: CommandOutcome) -> Vec<String> {
    match o {
        CommandOutcome::Reply(lines) => lines
            .iter()
            .map(pumbo_text::Component::plain_text)
            .collect(),
        other => panic!("not a reply: {other:?}"),
    }
}

/// Renders `text` until it comes out as `want`: on a busy runner a pull can
/// miss its deadline, and the next one is asked after the 1 s error cache.
async fn render_until(host: &Host, text: &str, player: u64, want: &str) {
    let deadline = Instant::now() + LONG;
    loop {
        let got = host.render(text, &[], Some(player)).await.plain_text();
        if got == want {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{text} renders as {got:?}, not {want:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Names the test provider `perm`; `auto` takes only pumbo-perms.
const PERM: &str = "permissions: { provider: perm }\n";

const PROVIDER: &str = "permission-provider: true\nprovides:\n  - { service: \"pumbo:permissions\", version: \"1.0\" }";

mod commands;
mod per_server;
mod permissions;
mod placeholders;
mod provider;
mod services;
