//! Plugin for pumbo-host tests. Behaviour comes from the command, the player
//! name and `config.yml` of the plugin, so one module covers many cases:
//!
//! - commands (with `prefix` from the config): `/spin` (endless loop),
//!   `/hostloop` (endless loop that calls the host), `/busy <ms>` (works
//!   that long without calling the host),
//!   `/panic`, `/reg <name> [umbrella] [virtual]` (registers a command),
//!   `/http <url>`, `/call <service> <method> <n>`, `/flood <n>`,
//!   `/sleep <ms>`, `/echo <text>`, `/alloc <mb>`, `/struct <file>` (a
//!   structure from the data directory into a new world); tab completion of `/echo`
//!   answers `<name>|<args>|<player>`, of `/sleep <ms>` after that long,
//! - `busy_init_ms` from the config: `init` works that long without
//!   calling the host; `hostloop_init`: `init` calls the host in an endless
//!   loop,
//! - gate by name prefix: `deny_`, `hold_` (released after 50 ms), `slow_` (passes after 5 s),
//!   `never_` (hold without release; both report `gate <name>` first), `locale_` (deny with the locale the
//!   gate sees), `early_` (title, action bar and boss bar, then a virtual
//!   world, all before the client is in play), otherwise pass,
//! - `on-pre-login` answers `pre_login` from the config (`force-online`,
//!   `force-offline`, `deny` for `deny_` players) and reports to `report`,
//! - `on-server-connect` to `loop` reconnects the player to `lobby` (import
//!   leading to the same event of the same plugin); to `games` denies
//!   `nogames*` players; a join to `lobby` of `togo*` players goes to `games`,
//! - `on-server-kicked` with "redirect me" in the reason moves to `lobby`,
//! - `on-chat` with `echo:<n>` sends `echo:<n-1>` back to the player,
//! - `on-profile` appends `tag` to the property `trail` (with `tag: slow`
//!   after 3 s),
//! - services: `ping <n>` calls `peer` with `n-1` (cycles A→B→A), `slow`,
//!   `spin`, `hang`, `size <n>` (answer of n bytes),
//! - shared services (part B): `/push <key> <value> [context]`,
//!   `/resolve <template>`, `/pub <topic> <count>`, `/metric <name> <value>
//!   [label]`, `/avail <service> <on|off>`, `/lookup <service>`, `/hasoff
//!   <uuid> <node>`; pull placeholders answer `pull:<key>:<arg>:<server>`
//!   (`slow` after 300 ms); bus events and service changes are reported to
//!   player `report`; a permission provider with `perms` from the config
//!   (loads of `slowload_` players take 500 ms, the first load of a
//!   `flaky_` player fails; `check-offline` calls are reported; `info`
//!   answers `info <server>`; `file` takes 500 ms for a file with
//!   `pumbo.test.slowfile` and refuses the first one with `pumbo.test.refuse`).

#![allow(clippy::panic)]

use std::cell::Cell;

use pumbo_sdk::bindings::pumbo::prox::admin::ParamKind;
use pumbo_sdk::config::Config;
use pumbo_sdk::services::{CallOptions, ServiceError};
use pumbo_sdk::text::{mini, plain};
use pumbo_sdk::{
    Action, Actor, CallReject, ChatReply, Command, CommandEvent, ConnectEvent, ConnectReply,
    Context, Description, GateReply, PermissionEntry, PermissionSet, PlaceholderRequest,
    PlayerInfo, PreLoginEvent, PreLoginReply, ProfilePatch, Property, PropertyChange, QueryContext,
    ServiceCall, ServiceRef, Text, TextTemplate,
};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(default)]
struct PermCfg {
    node: String,
    value: bool,
    /// `global`, `server=<name>` or `group=<name>`.
    ctx: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Cfg {
    /// Player that gets reports (bus events, service changes).
    report: u64,
    /// Entries of the permission provider; `fail_load` makes it fail.
    perms: Vec<PermCfg>,
    fail_load: bool,
    level: u32,
    #[schemars(extend("x-pumbo-secret" = true))]
    api_key: String,
    /// Each bus event takes this long (to fill the subscriber queue).
    bus_sleep_ms: u64,
    tag: String,
    peer: String,
    /// `describe` waits on an async import (sync export: wasmtime traps).
    bad_describe: bool,
    /// `init` fails.
    fail_init: bool,
    /// `init` works this long without calling the host.
    busy_init_ms: u64,
    /// `init` calls the host in an endless loop.
    hostloop_init: bool,
    /// Prefix of the command names, so several instances can be loaded.
    prefix: String,
    /// Answer to `on-pre-login`: `force-online`, `force-offline`, `deny`.
    pre_login: String,
}

#[derive(Default)]
struct TestPlugin {
    config: Config<Cfg>,
    calls: Cell<u64>,
    flaky_failed: Cell<bool>,
    file_refused: Cell<bool>,
}

/// Works `ms` milliseconds without calling the host (reading the WASI clock
/// is no host call for the time budget).
fn busy(ms: u64) {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut x: u64 = 0;
    while std::time::Instant::now() < end {
        x = std::hint::black_box(x.wrapping_add(1));
    }
}

/// Calls a synchronous import forever (each call returns to the host, but
/// the guest never waits).
fn host_loop() -> ! {
    loop {
        std::hint::black_box(pumbo_sdk::players::all());
    }
}

fn arg(e: &CommandEvent, i: usize) -> String {
    e.args.get(i).cloned().unwrap_or_default()
}

fn reply(e: &CommandEvent, msg: String) {
    if let Some(p) = e.player {
        pumbo_sdk::players::send_message(p, plain(msg));
    } else {
        pumbo_sdk::log::info(&msg);
    }
}

fn show(t: &Text) -> String {
    match t {
        Text::Plain(s) | Text::Mini(s) | Text::Legacy(s) | Text::Json(s) => s.clone(),
        Text::Template(t) => t.mini.clone(),
    }
}

fn ctx_of(s: &str) -> Context {
    if let Some(g) = s.strip_prefix("group=") {
        Context::Group(g.into())
    } else if let Some(v) = s.strip_prefix("server=") {
        Context::Server(v.into())
    } else {
        Context::Global
    }
}

fn err_name(e: &ServiceError) -> String {
    match e {
        ServiceError::Rejected(s) => format!("rejected({s})"),
        other => format!("{other:?}").to_ascii_lowercase(),
    }
}

async fn call(
    service: &str,
    method: &str,
    n: u64,
    ctx: Option<u64>,
    timeout_ms: Option<u32>,
) -> Result<Vec<u8>, ServiceError> {
    pumbo_sdk::services::call(
        service.to_string(),
        method.to_string(),
        n.to_le_bytes().to_vec(),
        CallOptions {
            timeout_ms,
            player: None,
            ctx,
        },
    )
    .await
}

fn num(b: &[u8]) -> u64 {
    let mut a = [0u8; 8];
    for (d, s) in a.iter_mut().zip(b) {
        *d = *s;
    }
    u64::from_le_bytes(a)
}

mod plugin;

pumbo_sdk::plugin!(TestPlugin, suggest);
