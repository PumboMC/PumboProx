//! Built-in version translation (plan E3b) against real 26.3 servers: for
//! every client protocol 767–776 a test client goes through the proxy to
//! Pumpkin 0.2.0 and to vanilla 26.3, gets chunks (checked in its own
//! format), answers keep-alives for `PUMBO_MV_IDLE_SECS` (default 60),
//! chats, runs a command and gets kicked from the server console with a
//! reason. All clients of one backend play at the same time, joining 2 s
//! apart: every player spawn must follow that player's info, stacks given
//! with components (`GIVES`) must arrive, a bed, a pot and a sign placed at
//! the spawn must come in the client's layout (bed block entities before
//! 26.2), and a `tellraw` link must keep its click event in the client's
//! layout. `PUMBO_ONLY` with 777 adds a 26.3 client (no translation) first.
//! Every client digs dirt by hand, stone with a pickaxe and a log with an axe
//! placed next to it (`DIGS`), in survival, after the vanilla mining time:
//! each block must end as air, with the actions acknowledged. Player chat from
//! Pumpkin (`disguised_chat` with its own `raw` chat type) must point at a
//! `raw` entry of the client's registry. Every client shoots a bow: every arrow
//! must fall and land (`in_ground`) with the velocities a 26.3 client got.
//!
//! Ignored by default (starts a Pumpkin binary and a Java server):
//! `cargo test -p pumbo-prox --test translate_mv -- --ignored --nocapture`
//!
//! - `PUMBO_PUMPKIN_BIN`: Pumpkin 0.2.0 binary; its directory needs a
//!   `pumpkin.toml` template like the E3 tests (telemetry off, proxy off,
//!   offline); the test writes the forwarding and the address.
//! - `PUMBO_JARS`: server jars (default `~/.cache/pumbo-datagen`).
//! - `PUMBO_MV_WORK`: working directory (default `target/pumbo-mv`).
//! - `PUMBO_MV_RECORD`: also plays a 26.3 client (no translation) on the first
//!   backend and stores what it got there, for `pumbo-translate`'s benchmark.
//! - `PUMBO_ONLY`: comma-separated protocols; `PUMBO_MV_BACKENDS`: `pumpkin`, `vanilla` or both.
//!
//! `older_clients_switch_servers`: the same clients on two Pumpkin 0.2.0
//! servers, `/server` to the second and back (a new translator per backend),
//! chunks after every join, then the kick.
//!
//! Ports 25650–25653.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{module, secret_file, start_proxy, toml_path};
use pumbo_datagen::record::{Server, prepare_dir};
use pumbo_protocol::packets::common::{
    ClientInformation, KeepAlive, Ping, Pong, ResourcePackPush, ResourcePackResponse,
    ServerboundCustomPayload,
};
use pumbo_protocol::packets::configuration::{
    AcceptCodeOfConduct, FinishConfiguration, SelectKnownPacks,
};
use pumbo_protocol::packets::login::{LoginAcknowledged, LoginCompression, LoginStart};
use pumbo_protocol::packets::play::{Chat, ChatCommand, LastSeen};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::types::WriteExt;
use pumbo_protocol::{Direction, PacketKind, Phase, ProtocolVersion};
use pumbo_testclient::Client;

const KICK: &str = "Bye from the server";
/// Items given to every player before the kick.
const GIVES: &[&str] = &[
    "diamond_sword[enchantments={sharpness:5}]",
    "cooked_beef 5",
    "diamond_chestplate[trim={material:\"minecraft:gold\",pattern:\"minecraft:sentry\"}]",
    "player_head[profile={name:\"Notch\"}]",
    "decorated_pot",
    "bread[consumable={consume_seconds:3.0}]",
    "iron_pickaxe[tool={rules:[{blocks:\"minecraft:stone\",speed:20.0}]}]",
    "leather_helmet[equippable={slot:\"head\",equip_sound:\"item.armor.equip_gold\"}]",
];

/// Blocks each client digs: block, hotbar slot (0: iron pickaxe, 1: iron axe,
/// 8: empty hand) and vanilla mining ticks with that item.
const DIGS: &[(&str, i16, u64)] = &[("dirt", 8, 15), ("stone", 0, 8), ("oak_log", 1, 10)];

/// Where client `protocol` digs block `k` of `DIGS`: a cell two blocks around
/// its spawn `at`, one to three above its feet, different for every client.
fn dig_cell(protocol: i32, k: usize, at: [i64; 3]) -> [i64; 3] {
    let ring: Vec<(i64, i64)> = (-2..=2_i64)
        .flat_map(|dx| (-2..=2_i64).map(move |dz| (dx, dz)))
        .filter(|(dx, dz)| dx.abs().max(dz.abs()) == 2)
        .collect();
    let c = (protocol.min(777) - 767) as usize * DIGS.len() + k;
    let (dx, dz) = ring[c % ring.len()];
    [at[0] + dx, at[1] + 1 + (c / ring.len()) as i64, at[2] + dz]
}

fn block_pos(p: [i64; 3]) -> i64 {
    ((p[0] & 0x3FF_FFFF) << 38) | ((p[2] & 0x3FF_FFFF) << 12) | (p[1] & 0xFFF)
}

fn env_path(key: &str, default: &str) -> PathBuf {
    std::env::var_os(key).map_or_else(|| PathBuf::from(default), PathBuf::from)
}

fn idle() -> Duration {
    Duration::from_secs(
        std::env::var("PUMBO_MV_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60),
    )
}

fn player(protocol: i32) -> String {
    format!("Mv{protocol}")
}

// ---------------------------------------------------------------- chunk check

fn var_int(r: &mut &[u8]) -> Result<i32, String> {
    let mut v = 0u32;
    for shift in 0..5 {
        let (&b, rest) = r.split_first().ok_or("eof")?;
        *r = rest;
        v |= u32::from(b & 0x7F) << (7 * shift);
        if b & 0x80 == 0 {
            return Ok(v as i32);
        }
    }
    Err("varint".into())
}

fn take<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    let (a, b) = r.split_at_checked(n).ok_or("eof")?;
    *r = b;
    Ok(a)
}

fn skip_nbt(r: &mut &[u8], tag: u8, depth: usize) -> Result<(), String> {
    if depth > 64 {
        return Err("nbt depth".into());
    }
    let be = |r: &mut &[u8], n: usize| -> Result<usize, String> {
        Ok(take(r, n)?
            .iter()
            .fold(0usize, |a, b| (a << 8) | usize::from(*b)))
    };
    match tag {
        0 => {}
        1 => drop(take(r, 1)?),
        2 => drop(take(r, 2)?),
        3 | 5 => drop(take(r, 4)?),
        4 | 6 => drop(take(r, 8)?),
        7 => {
            let n = be(r, 4)?;
            take(r, n)?;
        }
        8 => {
            let n = be(r, 2)?;
            take(r, n)?;
        }
        9 => {
            let t = take(r, 1)?[0];
            for _ in 0..be(r, 4)? {
                skip_nbt(r, t, depth + 1)?;
            }
        }
        10 => loop {
            let t = take(r, 1)?[0];
            if t == 0 {
                break;
            }
            let n = be(r, 2)?;
            take(r, n)?;
            skip_nbt(r, t, depth + 1)?;
        },
        11 => {
            let n = be(r, 4)?;
            take(r, n * 4)?;
        }
        12 => {
            let n = be(r, 4)?;
            take(r, n * 8)?;
        }
        t => return Err(format!("nbt tag {t}")),
    }
    Ok(())
}

fn container(
    r: &mut &[u8],
    protocol: i32,
    entries: usize,
    indirect: u8,
    limit: usize,
) -> Result<(), String> {
    let bits = take(r, 1)?[0];
    let check = |id: i32| {
        if (0..limit as i32).contains(&id) {
            Ok(())
        } else {
            Err(format!("id {id} >= {limit}"))
        }
    };
    if bits == 0 {
        check(var_int(r)?)?;
    } else if bits <= indirect {
        for _ in 0..var_int(r)? {
            check(var_int(r)?)?;
        }
    }
    let longs = if bits == 0 {
        0
    } else {
        entries.div_ceil(64 / usize::from(bits))
    };
    if protocol < 770 {
        let n = var_int(r)? as usize;
        if n != longs {
            return Err(format!("{n} longs for {bits} bits"));
        }
    }
    take(r, longs * 8)?;
    Ok(())
}

/// A `level_chunk_with_light` in the client's own format, read to the end.
fn check_chunk(protocol: i32, payload: &[u8], states: usize, biomes: usize) -> Result<(), String> {
    let mut r = payload;
    take(&mut r, 8)?;
    if protocol < 770 {
        let t = take(&mut r, 1)?[0];
        skip_nbt(&mut r, t, 0)?;
    } else {
        for _ in 0..var_int(&mut r)? {
            var_int(&mut r)?;
            let n = var_int(&mut r)? as usize;
            take(&mut r, n * 8)?;
        }
    }
    let n = var_int(&mut r)? as usize;
    let mut data = take(&mut r, n)?;
    let mut sections = 0;
    while !data.is_empty() {
        if protocol == 770 && data.iter().all(|b| *b == 0) && sections == 24 {
            break; // 1.21.5 pads the buffer.
        }
        take(&mut data, if protocol >= 775 { 4 } else { 2 })?;
        container(&mut data, protocol, 4096, 8, states)?;
        container(&mut data, protocol, 64, 3, biomes)?;
        sections += 1;
    }
    if sections != 24 {
        return Err(format!("{sections} sections"));
    }
    for _ in 0..var_int(&mut r)? {
        take(&mut r, 3)?;
        var_int(&mut r)?;
        let t = take(&mut r, 1)?[0];
        skip_nbt(&mut r, t, 0)?;
    }
    for _ in 0..4 {
        let n = var_int(&mut r)? as usize;
        take(&mut r, if protocol >= 777 { n } else { n * 8 })?;
    }
    for _ in 0..2 {
        for _ in 0..var_int(&mut r)? {
            let n = var_int(&mut r)? as usize;
            if n != 2048 {
                return Err(format!("light array of {n}"));
            }
            take(&mut r, n)?;
        }
    }
    if !r.is_empty() {
        return Err(format!("{} bytes left", r.len()));
    }
    Ok(())
}

/// An arrow as one client got it: the vertical velocities (spawn, then `set_entity_motion`),
/// and whether it ended in the ground (`in_ground`, 1.21.2+) or was removed.
#[derive(Debug, Default)]
struct Arrow {
    vys: Vec<f64>,
    in_ground: bool,
    removed: bool,
}

/// The vertical part of a velocity: `LpVec3` since 1.21.9, shorts (1/8000) before.
fn velocity_y(protocol: i32, r: &mut &[u8]) -> Result<f64, String> {
    if protocol < 773 {
        let v = take(r, 6)?;
        return Ok(f64::from(i16::from_be_bytes([v[2], v[3]])) / 8000.0);
    }
    let b0 = take(r, 1)?[0];
    if b0 == 0 {
        return Ok(0.0);
    }
    let b1 = take(r, 1)?[0];
    let rest = u64::from(u32::from_be_bytes(take(r, 4)?.try_into().unwrap()));
    let packed = (rest << 16) | (u64::from(b1) << 8) | u64::from(b0);
    let mut scale = u64::from(b0 & 3);
    if b0 & 4 != 0 {
        scale |= (var_int(r)? as u64) << 2;
    }
    let unit = ((packed >> 18) & 0x7FFF) as f64;
    Ok((unit.min(32766.0) * 2.0 / 32766.0 - 1.0) * scale as f64)
}

/// Follows the arrows (`add_entity` of `arrow_type`).
fn track_arrow(
    arrows: &mut std::collections::BTreeMap<i32, Arrow>,
    protocol: i32,
    arrow_type: i32,
    name: &str,
    payload: &[u8],
) -> Result<(), String> {
    let mut r = payload;
    if name == "remove_entities" {
        for _ in 0..var_int(&mut r)? {
            if let Some(a) = arrows.get_mut(&var_int(&mut r)?) {
                a.removed = true;
            }
        }
        return Ok(());
    }
    let id = var_int(&mut r)?;
    if name == "add_entity" {
        take(&mut r, 16)?;
        if var_int(&mut r)? != arrow_type {
            return Ok(());
        }
        // The position, then the velocity (after the angles and the data before 1.21.9).
        take(&mut r, 24)?;
        if protocol < 773 {
            take(&mut r, 3)?;
            var_int(&mut r)?;
        }
        let vys = vec![velocity_y(protocol, &mut r)?];
        arrows.insert(
            id,
            Arrow {
                vys,
                ..Arrow::default()
            },
        );
        return Ok(());
    }
    let Some(a) = arrows.get_mut(&id) else {
        return Ok(());
    };
    if name == "set_entity_motion" {
        a.vys.push(velocity_y(protocol, &mut r)?);
        return Ok(());
    }
    // `set_entity_data`: bytes, ints and booleans (serializers 0, 1 and 8 in every version);
    // `in_ground` is 10.
    loop {
        let index = take(&mut r, 1)?[0];
        if index == u8::MAX {
            return Ok(());
        }
        match var_int(&mut r)? {
            0 => {
                take(&mut r, 1)?;
            }
            1 => {
                var_int(&mut r)?;
            }
            8 => {
                let v = take(&mut r, 1)?[0] == 1;
                if index == 10 {
                    a.in_ground = v;
                }
            }
            _ => return Ok(()),
        }
    }
}

// ---------------------------------------------------------------- client

#[derive(Debug, Default)]
struct Outcome {
    protocol: i32,
    joined: bool,
    chunks: usize,
    bad_chunks: Vec<String>,
    keep_alives: u32,
    chat: bool,
    command: bool,
    kick: Option<String>,
    error: Option<String>,
    frames: usize,
    bytes: usize,
    /// Play packet name → count.
    kinds: std::collections::BTreeMap<String, usize>,
    /// Valid chunks after each play `login` (one per server visited).
    chunks_per_login: Vec<usize>,
    /// Players in the client's player list (`player_info_update` add, minus removals).
    infos: std::collections::HashSet<uuid::Uuid>,
    /// Other players spawned with `add_entity` after their player info.
    players_seen: std::collections::BTreeSet<uuid::Uuid>,
    /// Players spawned before their player info (invisible in a real client).
    players_without_info: Vec<uuid::Uuid>,
    /// `player_info_update` payloads the client's codec rejects.
    bad_infos: Vec<String>,
    /// `block_entity_data` by block entity type, and NBT not in the client's layout.
    block_entities: std::collections::BTreeMap<String, usize>,
    bad_block_entities: Vec<String>,
    /// The `tellraw` link arrived with its click event in the client's layout.
    link: Option<bool>,
    /// Block changes to a cobblestone wall state of the client's version.
    walls: usize,
    /// Last state of each `DIGS` cell, the last `player_action` sequence sent and the highest
    /// acknowledged.
    dig_states: [Option<u32>; 3],
    dig_sequence: i32,
    dig_acked: i32,
    /// The player's own attributes (name, base value) as last updated.
    attributes: std::collections::BTreeMap<String, f64>,
    /// Chat types (in the client's registry) of `disguised_chat` with a test token.
    disguised_chat_types: std::collections::BTreeSet<String>,
    /// Arrows by entity ID (every client shoots one) and the client's own shot.
    arrows: std::collections::BTreeMap<i32, Arrow>,
    shot: bool,
}

/// Where each client (proxy port, protocol) spawned, for blocks placed from the console.
static SPAWN: std::sync::Mutex<Vec<(u16, i32, [i64; 3])>> = std::sync::Mutex::new(Vec::new());

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

// ---------------------------------------------------------------- backends

enum Backend {
    Pumpkin(Child),
    Vanilla(Server),
}

impl Backend {
    fn command(&mut self, cmd: &str) {
        match self {
            Backend::Pumpkin(child) => {
                let stdin = child.stdin.as_mut().unwrap();
                let _ = writeln!(stdin, "{cmd}");
                let _ = stdin.flush();
            }
            Backend::Vanilla(s) => s.command(cmd),
        }
    }

    fn stop(self) {
        match self {
            Backend::Vanilla(s) => s.stop(),
            Backend::Pumpkin(mut child) => {
                let _ = child.stdin.as_mut().map(|s| writeln!(s, "stop"));
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(30) {
                    if let Ok(Some(_)) = child.try_wait() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                eprintln!("pumpkin pid {} did not stop, killing it", child.id());
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn wait_port(addr: SocketAddr, limit: Duration) {
    let start = Instant::now();
    while std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err() {
        assert!(start.elapsed() < limit, "{addr} not ready");
        std::thread::sleep(Duration::from_millis(300));
    }
}

const SECRET: &str = "pumbo-mv-pumpkin-secret-0123456789";
/// All test clients come from 127.0.0.1 at once.
const LIMITS: &str = "limits:\n  connections-per-ip-per-second: 1000\n  concurrent-per-ip: 1000\n";

fn start_pumpkin(dir: &Path, port: u16) -> Backend {
    let bin = env_path("PUMBO_PUMPKIN_BIN", "pumpkin");
    let template = std::fs::read_to_string(bin.with_file_name("pumpkin.toml")).unwrap();
    std::fs::create_dir_all(dir).unwrap();
    let mut cfg = template.replacen(
        "[networking.proxy]\nenabled = false",
        "[networking.proxy]\nenabled = true",
        1,
    );
    cfg = cfg.replacen(
        "[networking.proxy.velocity]\nenabled = false\nsecret = \"\"",
        &format!("[networking.proxy.velocity]\nenabled = true\nsecret = \"{SECRET}\""),
        1,
    );
    let java = cfg.find("[networking.java]").unwrap();
    let at = java + cfg[java..].find("address = ").unwrap();
    let end = at + cfg[at..].find('\n').unwrap();
    cfg.replace_range(at..end, &format!("address = \"127.0.0.1:{port}\""));
    assert!(
        cfg.contains("[telemetry]\nenabled = false"),
        "telemetry must be off"
    );
    // Idle players must not die.
    cfg = cfg.replacen(
        "default_difficulty = \"Normal\"",
        "default_difficulty = \"Peaceful\"",
        1,
    );
    // Players dig next to the spawn (`DIGS`), like vanilla's `spawn-protection=0` in the tests.
    cfg = cfg.replacen("spawn_protection = 16", "spawn_protection = 0", 1);
    assert!(
        cfg.contains(&format!("secret = \"{SECRET}\"")),
        "template must have the proxy off"
    );
    std::fs::write(dir.join("pumpkin.toml"), cfg).unwrap();
    let log = std::fs::File::create(dir.join("server.out")).unwrap();
    let child = Command::new(&bin)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .spawn()
        .unwrap();
    eprintln!("pumpkin pid {}", child.id());
    Backend::Pumpkin(child)
}

fn start_vanilla(dir: &Path) -> Backend {
    let home = std::env::var("HOME").unwrap_or_default();
    let jar =
        env_path("PUMBO_JARS", &format!("{home}/.cache/pumbo-datagen")).join("26.3/server.jar");
    prepare_dir(dir, 25652, 777).unwrap();
    // Every test player may join; the code of conduct stays on (older clients get it accepted).
    let props = std::fs::read_to_string(dir.join("server.properties")).unwrap();
    let props = props
        .replace("white-list=true", "white-list=false")
        .replace("enforce-whitelist=true", "enforce-whitelist=false")
        .replace("max-players=5", "max-players=20\ndifficulty=peaceful");
    std::fs::write(dir.join("server.properties"), props).unwrap();
    let mut server = Server::start(dir, &jar, "java").unwrap();
    eprintln!("vanilla pid {}", server.pid);
    server
        .wait_ready(
            SocketAddr::from(([127, 0, 0, 1], 25652)),
            Duration::from_secs(240),
        )
        .unwrap();
    Backend::Vanilla(server)
}

mod older_clients;
mod session;
