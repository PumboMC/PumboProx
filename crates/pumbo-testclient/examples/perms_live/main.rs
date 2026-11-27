//! The live scenario of PumboPerms: bots join the test network through the
//! proxy, or a lone Pumpkin, and run the steps a client has to see.
//! `tools/perms-live.sh` in pumbo-plugins writes the data, starts, restarts
//! and kills the servers; this driver plays the players and reads the logs.
//!
//! ```text
//! perms_live --uuid <nick>        offline UUID behind the proxy (MD5, v3)
//! perms_live --solo-uuid <nick>   offline UUID on a lone Pumpkin (SHA-256)
//! perms_live network <proxy ip:port> <network dir> [step...]
//! perms_live solo <server ip:port> <server dir> [step...]
//! ```
//!
//! Network steps: N1 N2 N3 N4 N5 N5b N6 N7 N8 N9 N15 N14 by default; N10 checks the
//! data after a restart (the script runs it after `down` and `up`), N11 the
//! same and the time PumboPerms took to open its database after the SIGKILL.
//! N1p, N10p and N11p are their proxy parts, for servers without PumboBridge.
//! N12 (load, `PERMS_LIVE_N12_SECS`, 300) and N13 (long run with
//! `<network dir>/footprint.log`, `PERMS_LIVE_N13_SECS`, 3600) run only when
//! named. Their bots (`PpOp7x`, `PpPlain7x`, `PpPend7x`, `PpSlow7x`) must be
//! ops on survival: Pumpkin kicks anyone else who sends more than about one
//! command a second. N16 runs only when named, after the script gave the
//! proxy a new database with 400 000 names and `memory-mb: 64`.
//! `soak` is the long run of `tools/perms-soak.sh` (its variables are on
//! the step).
//! Solo steps: J1-J7; J8a and J8b are the two halves of J8 (data made by the
//! released 0.1.2-beta, then read by this build), the script swaps the file
//! between them. J10 runs only when named, on a lone Pumpkin the script gave
//! the same database and `max_memory_mb = 64` for PumboPerms.
//! Logs are `<dir>/<proxy|lobby|survival>/console.log` and
//! `<server dir>/console.log`. Each step prints `PASS <step>` or
//! `FAIL <step>: <why>`; any failure exits with 1.
//! `PUMBO_PROTOCOL` (777) is the protocol of the bots. On Pumpkin 0.1.0-dev
//! (776) every player gets the whole command tree, so N4, N5, N5b and N10
//! skip their checks of the tree there and keep the rest (refused commands,
//! `/pp` answers). Bans go through `/pb`:
//! on Pumpkin 0.2.0 the `/ban` shortcut of PumboBans keeps the vanilla
//! permission (`minecraft:command.ban`) in the command tree.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pumbo_data::DataVersion;
use pumbo_protocol::{PacketKind, Phase, ProtocolVersion, VersionModule};
use pumbo_testclient::player::saw;
use pumbo_testclient::{JoinOptions, Player};
use uuid::Uuid;

type Step = Result<(), String>;

const ADMIN: &str = "PpAdm7x";
const MODERATOR: &str = "PpMod7x";
const VICTIM: &str = "PpVic7x";
const OP: &str = "PpOp7x";
const VIP: &str = "PpVip7x";
const PENDING: &str = "PpPend7x";
const PLAIN: &str = "PpPlain7x";
const SLOW: &str = "PpSlow7x";
const STRANGER: &str = "PpNew7x";
/// Bots of N12 and N13, besides the admin. All bots share 127.0.0.1, so
/// `tools/dev-network.sh` raises the proxy's per-address limits.
const LOAD: [&str; 4] = [OP, PLAIN, PENDING, SLOW];
const LOGS: [&str; 3] = ["proxy", "lobby", "survival"];
/// Names in the database of N16 and J10, as `names_fixture` of
/// pumbo-perms-core writes them: `Player<i>` with the UUID
/// `00000000-0000-4000-8000-<i in 12 digits>`.
const NAMES: u32 = 400_000;

fn env_secs(var: &str, default: u64) -> u64 {
    std::env::var(var)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

struct Live {
    addr: SocketAddr,
    dir: PathBuf,
    module: Arc<dyn VersionModule>,
    /// A lone Pumpkin: its log is `<dir>/console.log`.
    solo: bool,
}

impl Live {
    async fn bot(&self, name: &str) -> Result<Player, String> {
        // A bot that just left stays on the proxy until its session there
        // ends, which can take longer than a new login.
        let started = tokio::time::Instant::now();
        let mut waited = false;
        loop {
            match Player::join(self.addr, self.module.clone(), JoinOptions::new(name)).await {
                Err(e)
                    if e.to_string().contains("already connected to this proxy")
                        && started.elapsed() < Duration::from_secs(5) =>
                {
                    waited = true;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                other => {
                    if waited {
                        println!(
                            "WAIT {name}: the proxy ended the last session after {} ms",
                            started.elapsed().as_millis()
                        );
                    }
                    return other.map_err(|e| format!("{name} cannot join: {e}"));
                }
            }
        }
    }

    /// A bot on `survival` (behind the proxy) or on the lone server.
    async fn on_survival(&self, name: &str) -> Result<Player, String> {
        let mut p = self.bot(name).await?;
        if !self.solo {
            to_server(&mut p, "survival").await?;
        }
        Ok(p)
    }

    fn log(&self, who: &str) -> String {
        let path = if self.solo {
            self.dir.join("console.log")
        } else {
            self.dir.join(who).join("console.log")
        };
        std::fs::read_to_string(path).unwrap_or_default()
    }

    async fn wait_log(&self, who: &str, needle: &str, secs: u64) -> Step {
        self.wait_log_after(who, 0, needle, secs).await
    }

    /// Like `wait_log`, in what the log got after its first `from` bytes.
    async fn wait_log_after(&self, who: &str, from: usize, needle: &str, secs: u64) -> Step {
        for _ in 0..secs * 4 {
            if self
                .log(who)
                .get(from..)
                .is_some_and(|new| new.contains(needle))
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(format!("the {who} log has no \"{needle}\" after {secs} s"))
    }

    fn log_lacks(&self, who: &str, needle: &str) -> Step {
        match self.log(who).contains(needle) {
            true => Err(format!("the {who} log has \"{needle}\"")),
            false => Ok(()),
        }
    }

    /// Lengths of the network logs now, to read only what comes after.
    fn log_ends(&self) -> Vec<usize> {
        LOGS.iter().map(|w| self.log(w).len()).collect()
    }

    /// No trapped plugin call on the proxy and no failed Wasm call on the
    /// servers since `ends`. A lone Pumpkin has one log: give one end.
    fn no_plugin_errors(&self, ends: &[usize]) -> Step {
        for (who, from) in LOGS.iter().zip(ends) {
            let log = self.log(who);
            let new = log.get(*from..).unwrap_or(&log);
            let bad = |l: &&str| {
                l.contains("time budget exceeded") || (l.contains("Wasm") && l.contains("failed"))
            };
            if let Some(line) = new.lines().find(bad) {
                let who = if self.solo { "server" } else { *who };
                return Err(format!("the {who} log has: {line}"));
            }
        }
        Ok(())
    }

    /// Whether the command tree shows a player's rights. Pumpkin 0.1.0-dev
    /// (protocol 776) sends every player its whole tree and checks the rights
    /// only when a command runs (`command/client_suggestions.rs`), so there
    /// `step` checks the refused command alone and says so.
    fn tree_shows_rights(&self, step: &str) -> bool {
        if self.module.protocol() != ProtocolVersion::V776 {
            return true;
        }
        println!(
            "{step}: Pumpkin 0.1.0-dev sends every player its whole command tree, so the step checks the refused command, not the tree"
        );
        false
    }

    fn pid(&self, who: &str) -> Result<String, String> {
        let path = self.dir.join(who).join("pid");
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| s.split_whitespace().next().map(str::to_string))
            .ok_or_else(|| format!("no pid in {}", path.display()))
    }
}

async fn pump(p: &mut Player, ms: u64, until: impl FnMut(&Player) -> bool) -> Result<bool, String> {
    p.pump(Duration::from_millis(ms), until)
        .await
        .map_err(|e| format!("{}: {e}", p.opts.name))
}

/// Waits up to 5 s for the server to announce the join of `p`: Pumpkin
/// 0.1.0-dev finishes a join, and so learns the name, some time after the
/// play login.
async fn until_joined(p: &mut Player) -> Step {
    match pump(p, 5000, |p| {
        p.messages
            .iter()
            .any(|m| m.contains("multiplayer.player.joined"))
    })
    .await?
    {
        true => Ok(()),
        false => Err(format!(
            "{}: no join message 5 s after the login",
            p.opts.name
        )),
    }
}

/// Keeps every bot answering while time passes.
async fn idle(bots: &mut [&mut Player], secs: u64) -> Step {
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < until {
        for p in bots.iter_mut() {
            pump(p, 100, |_| false).await?;
        }
    }
    Ok(())
}

/// Sends a command and returns the system messages that answer it.
async fn ask(p: &mut Player, line: &str) -> Result<Vec<String>, String> {
    let before = p.messages.len();
    p.command(line.trim_start_matches('/'))
        .await
        .map_err(|e| format!("{}: /{line}: {e}", p.opts.name))?;
    pump(p, 5000, |p| p.messages.len() > before).await?;
    pump(p, 400, |_| false).await?;
    Ok(p.messages.get(before..).unwrap_or_default().to_vec())
}

/// Sends a command and waits up to `secs` for a system message with
/// `needle`; returns every message that came in meanwhile.
async fn ask_for(
    p: &mut Player,
    line: &str,
    needle: &str,
    secs: u64,
) -> Result<Vec<String>, String> {
    let before = p.messages.len();
    p.command(line.trim_start_matches('/'))
        .await
        .map_err(|e| format!("{}: /{line}: {e}", p.opts.name))?;
    let has = |p: &Player| {
        p.messages
            .get(before..)
            .is_some_and(|m| m.iter().any(|m| m.contains(needle)))
    };
    pump(p, secs * 1000, has).await?;
    Ok(p.messages.get(before..).unwrap_or_default().to_vec())
}

/// The server refused the command (unknown to this player, or no right).
fn denied(lines: &[String]) -> bool {
    lines.iter().any(|l| {
        let l = l.to_ascii_lowercase();
        ["unknown", "incomplete", "permission", "not allowed"]
            .iter()
            .any(|w| l.contains(w))
    })
}

/// The answer says the command did what it asks for (or that it already was
/// so): a reply that only fails to refuse it does not count.
fn confirmed(line: &str, lines: &[String]) -> bool {
    let has = |words: &[&str]| {
        lines.iter().any(|l| {
            let l = l.to_ascii_lowercase();
            words.iter().any(|w| l.contains(w))
        })
    };
    let mut words = line.trim_start_matches('/').split_whitespace();
    match (words.next(), words.next()) {
        (Some("pp"), Some("help")) => !lines.is_empty(),
        // PumboPerms: the texts of its changes (lang/en.yml).
        (Some("pp"), _) => has(&[
            "set ",
            "removed ",
            "inherits",
            "inherit ",
            " created.",
            "weight of group",
            "added ",
            "has no ",
            "nothing changed",
            "already exists",
            "already on the track",
        ]),
        // PumboBans tells the operator about the lifted punishment.
        (Some("pb"), Some("unban")) => has(&["lifted"]),
        (Some("pb"), _) => has(&["banned", "muted", "kicked", "warned"]),
        (Some("gamemode"), _) => has(&["game mode", "gamemode"]),
        (Some("tick"), _) => has(&["tick", "frozen"]),
        _ => false,
    }
}

/// Sends a command that must work and waits up to 10 s for the answer that
/// confirms it.
async fn must_run(p: &mut Player, line: &str) -> Step {
    let before = p.messages.len();
    p.command(line.trim_start_matches('/'))
        .await
        .map_err(|e| format!("{}: /{line}: {e}", p.opts.name))?;
    let answer = |p: &Player| p.messages.get(before..).unwrap_or_default().to_vec();
    // Pumpkin says nothing to a game mode the player already has (from an
    // earlier step in the same world): then only a refusal counts.
    let no_change = line.trim_start_matches('/') == "gamemode creative"
        && p.logins.last().is_some_and(|l| l.game_mode == 1);
    let wait = if no_change { 2000 } else { 10_000 };
    pump(p, wait, |p| {
        let a = answer(p);
        denied(&a) || confirmed(line, &a)
    })
    .await?;
    // As long as ask: the servers get the change a little after the proxy
    // confirms it, and some steps have no packet that shows its arrival.
    pump(p, 400, |_| false).await?;
    let lines = answer(p);
    if denied(&lines) {
        return Err(format!("{}: /{line} was refused: {lines:?}", p.opts.name));
    }
    if no_change {
        return Ok(());
    }
    match confirmed(line, &lines) {
        true => Ok(()),
        false => Err(format!(
            "{}: /{line} was not confirmed in 10 s: {lines:?}",
            p.opts.name
        )),
    }
}

async fn must_fail(p: &mut Player, line: &str) -> Step {
    let lines = ask(p, line).await?;
    match denied(&lines) {
        true => Ok(()),
        false => Err(format!(
            "{}: /{line} was not refused: {lines:?}",
            p.opts.name
        )),
    }
}

/// `/pp ... permission check <node>` says true.
async fn check_true(admin: &mut Player, user: &str, node: &str) -> Result<bool, String> {
    let lines = ask(admin, &format!("pp user {user} permission check {node}")).await?;
    // One message holds the answer and the lines that explain it.
    Ok(lines
        .iter()
        .flat_map(|m| m.lines())
        .any(|l| l.contains(node) && l.trim_end().ends_with("true")))
}

/// The root of the player's command tree has `name`.
fn tree_has(p: &Player, name: &str) -> bool {
    let Some(c) = &p.commands else {
        return false;
    };
    let node = |i: i32| usize::try_from(i).ok().and_then(|i| c.nodes.get(i));
    node(c.root).is_some_and(|root| {
        root.children
            .iter()
            .filter_map(|i| node(*i))
            .any(|n| n.name.as_deref() == Some(name))
    })
}

async fn to_server(p: &mut Player, server: &str) -> Step {
    let logins = p.logins.len();
    p.command(&format!("server {server}"))
        .await
        .map_err(|e| format!("{}: /server {server}: {e}", p.opts.name))?;
    if !pump(p, 30_000, |p| p.logins.len() > logins).await? {
        return Err(format!(
            "{} did not reach {server}: {:?}",
            p.opts.name, p.disconnect
        ));
    }
    // The server's command tree comes once it has the player in play.
    let tree_after_login = |p: &Player| {
        let play = |k: PacketKind| move |e: &(Phase, PacketKind)| *e == (Phase::Play, k);
        p.kinds
            .iter()
            .rposition(play(PacketKind::Login))
            .and_then(|i| p.kinds.get(i..))
            .is_some_and(|after| after.iter().any(play(PacketKind::Commands)))
    };
    match pump(p, 10_000, tree_after_login).await? {
        // PumboBridge then sets the player's permissions and sends the tree
        // again; nothing announces that, so the bot gives it a second.
        true => pump(p, 1000, |_| false).await.map(|_| ()),
        false => Err(format!(
            "{} got no command tree on {server} in 10 s: {:?}",
            p.opts.name, p.disconnect
        )),
    }
}

/// The victim of a ban left the server (kicked, or sent to another one).
async fn banned(victim: &mut Player) -> Result<bool, String> {
    let logins = victim.logins.len();
    pump(victim, 5000, |p| {
        p.disconnect.is_some() || p.logins.len() > logins
    })
    .await
}

/// Tab completion of `text`, as the client asks the proxy for it.
async fn suggest(p: &mut Player, text: &str) -> Result<Vec<String>, String> {
    let before = p.suggestions.len();
    let id = i32::try_from(before).unwrap_or(0) + 1;
    p.c.send(&pumbo_protocol::packets::play::CommandSuggestion {
        id,
        text: text.into(),
    })
    .await
    .map_err(|e| format!("{}: {text}: {e}", p.opts.name))?;
    if !pump(p, 5000, |p| p.suggestions.iter().any(|s| s.id == id)).await? {
        return Err(format!("no answer to {text}"));
    }
    let answer = p.suggestions.iter().rev().find(|s| s.id == id);
    Ok(answer
        .map(|s| s.matches.iter().map(|m| m.text.clone()).collect())
        .unwrap_or_default())
}

/// The track, inheritance and weight of N7.
async fn ranks_kept(admin: &mut Player) -> Step {
    let text = |lines: Vec<String>| lines.join("\n");
    let track = text(ask(admin, "pp track ranks info").await?);
    if !["1. helper", "2. builder", "3. mod"]
        .iter()
        .all(|g| track.contains(g))
    {
        return Err(format!("the track ranks changed: {track}"));
    }
    let parents = text(ask(admin, "pp group trial parent info").await?);
    if !parents.contains("builder") {
        return Err(format!("trial no longer inherits builder: {parents}"));
    }
    let builder = text(ask(admin, "pp group builder info").await?);
    if !builder
        .lines()
        .any(|l| l.contains("Weight") && l.contains("20"))
    {
        return Err(format!("builder lost its weight: {builder}"));
    }
    Ok(())
}

/// The last "database opened in <n> ms" of PumboPerms in a log.
fn opened_ms(log: &str) -> Option<u64> {
    log.lines().rev().find_map(|line| {
        let (_, after) = line.split_once("database opened in ")?;
        after.split_whitespace().next()?.parse().ok()
    })
}

/// Waits until PumboPerms opened its database (in the log of `who`) and
/// prints how long that took with the `NAMES` of N16 and J10.
async fn print_opened(l: &Live, step: &str, who: &str) -> Step {
    l.wait_log(who, "database opened in ", 60).await?;
    let ms = opened_ms(&l.log(who))
        .ok_or_else(|| format!("the {who} log does not say how long opening the database took"))?;
    println!("{step}: database with {NAMES} names opened in {ms} ms");
    Ok(())
}

/// `/pp user` finds the last of the `NAMES`, with its UUID.
async fn last_name_found(admin: &mut Player) -> Step {
    let last = NAMES - 1;
    let uuid = format!("00000000-0000-4000-8000-{last:012}");
    let line = format!("pp user Player{last} info");
    let lines = ask(admin, &line).await?;
    match lines.iter().any(|m| m.contains(&uuid)) {
        true => Ok(()),
        false => Err(format!("/{line} does not show {uuid}: {lines:?}")),
    }
}

mod load;
mod network;
mod solo;

use load::*;
use network::*;
use solo::*;

// ------------------------------------------------------------------ main

fn solo_uuid(nick: &str) -> Option<Uuid> {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, nick.as_bytes());
    Uuid::from_slice(digest.as_ref().get(..16)?).ok()
}

async fn run(l: &Live, step: &str) -> Step {
    match step {
        "N1" => n1(l).await,
        "N1p" => n1p(l).await,
        "N2" => n2(l).await,
        "N3" => n3(l).await,
        "N4" => n4(l).await,
        "N5" => n5(l).await,
        "N5b" => n5b(l).await,
        "N6" => n6(l).await,
        "N7" => n7(l).await,
        "N8" => n8(l).await,
        "N9" => n9(l).await,
        "N10" => n10(l).await,
        "N10p" => n10p(l).await,
        "N11" => n11(l).await,
        "N11p" => n11p(l).await,
        "N12" => n12(l).await,
        "N13" => n13(l).await,
        "N14" => n14(l).await,
        "N15" => n15(l).await,
        "N16" => n16(l).await,
        "soak" => soak(l).await,
        "J1" => j1(l).await,
        "J2" => j2(l).await,
        "J3" => j3(l).await,
        "J4" => j4(l).await,
        "J5" => j5(l).await,
        "J6" => j6(l).await,
        "J7" => j7(l).await,
        "J8a" => j8a(l).await,
        "J8b" => j8b(l).await,
        "J10" => j10(l).await,
        other => Err(format!("unknown step {other}")),
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match (arg(0), arg(1)) {
        (Some("--uuid"), Some(nick)) => {
            println!("{}", pumbo_identity::offline_uuid(nick).hyphenated());
            return std::process::ExitCode::SUCCESS;
        }
        (Some("--solo-uuid"), Some(nick)) => {
            if let Some(u) = solo_uuid(nick) {
                println!("{}", u.hyphenated());
            }
            return std::process::ExitCode::SUCCESS;
        }
        _ => {}
    }
    let (Some(kind @ ("network" | "solo")), Some(addr), Some(dir)) = (arg(0), arg(1), arg(2))
    else {
        eprintln!(
            "usage: perms_live --uuid <nick> | --solo-uuid <nick> | network <proxy ip:port> <network dir> [step...] | solo <server ip:port> <server dir> [step...]"
        );
        return std::process::ExitCode::from(2);
    };
    let Ok(addr) = addr.parse::<SocketAddr>() else {
        eprintln!("{addr} is not ip:port");
        return std::process::ExitCode::from(2);
    };
    let protocol = std::env::var("PUMBO_PROTOCOL")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(777);
    let Ok(tables) = pumbo_data::tables(ProtocolVersion(protocol)) else {
        eprintln!("no protocol data for {protocol}");
        return std::process::ExitCode::from(2);
    };
    let live = Live {
        addr,
        dir: PathBuf::from(dir),
        module: Arc::new(DataVersion::new(tables)),
        solo: kind == "solo",
    };
    let defaults: &[&str] = match live.solo {
        true => &["J1", "J2", "J3", "J7", "J4", "J5", "J6"],
        false => &[
            "N1", "N2", "N3", "N4", "N5", "N5b", "N6", "N7", "N8", "N9", "N15", "N14",
        ],
    };
    let steps: Vec<&str> = match args.get(3..) {
        Some(s) if !s.is_empty() => s.iter().map(String::as_str).collect(),
        _ => defaults.to_vec(),
    };
    let mut failed = false;
    for step in steps {
        match run(&live, step).await {
            Ok(()) => println!("PASS {step}"),
            Err(why) => {
                failed = true;
                println!("FAIL {step}: {why}");
            }
        }
    }
    match failed {
        true => std::process::ExitCode::FAILURE,
        false => std::process::ExitCode::SUCCESS,
    }
}
