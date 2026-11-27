//! What the built-in commands answer, for the console and in game, kept in
//! `tests/snapshots/command_replies.txt`: every reply line (plain text for
//! the console, the chat JSON for a player), what the command logs, the
//! messages that come later and what other players' sessions get. `PUMBO_SNAPSHOT_WRITE=1` writes the
//! file anew.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pumbo_core::profile::GameProfile;
use pumbo_prox::commands::{self, Source};
use pumbo_prox::plugins::Plugins;
use pumbo_prox::server::{Proxy, SessionCmd};
use pumbo_servers::State;
use pumbo_text::{Component, TextFormat};
use tokio::sync::mpsc::Receiver;
use uuid::Uuid;

const TAG: &str = "0.2.0+26.3-26.51";
const WAIT: Duration = Duration::from_secs(30);

fn cargo_build(args: &[&str], target: &Path) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ok = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args(["build", "--locked"])
        .args(args)
        .arg("--target-dir")
        .arg(target)
        .status()
        .unwrap()
        .success();
    assert!(ok, "cargo build {args:?}");
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fake_pumpkin() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let target = root().join("target/fake-pumpkin");
        cargo_build(&["-p", "fake-pumpkin"], &target);
        target.join("debug/fake-pumpkin")
    })
    .clone()
}

fn test_plugin() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let target = root().join("target/wasm-plugins");
        cargo_build(
            &[
                "-p",
                "pumbo-host-test-plugin",
                "--target",
                "wasm32-wasip2",
                "--profile",
                "plugin",
            ],
            &target,
        );
        target.join("wasm32-wasip2/plugin/pumbo_host_test_plugin.wasm")
    })
    .clone()
}

/// A failing test must not leave its servers running (own PIDs only).
struct Cleanup(Arc<pumbo_servers::Manager>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for pid in self.0.list().into_iter().filter_map(|s| s.pid) {
            let _ = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status();
        }
    }
}

/// A player with a session queue that the test reads.
struct Online {
    name: &'static str,
    id: Uuid,
    rx: Receiver<SessionCmd>,
    _guard: pumbo_prox::server::PlayerGuard,
}

async fn join(proxy: &Arc<Proxy>, name: &'static str, id: Uuid) -> Online {
    let profile = GameProfile {
        id,
        name: name.into(),
        properties: Vec::new(),
    };
    let addr = "127.0.0.1:40000".parse().unwrap();
    let (guard, rx) = proxy.register_player(&profile, addr).unwrap();
    if let Some(p) = proxy.plugins.get() {
        p.joined(
            profile,
            false,
            pumbo_prox::plugins::connection(addr, "localhost", 777),
        )
        .await
        .unwrap();
    }
    proxy.set_server(id, Some("lobby"));
    Online {
        name,
        id,
        rx,
        _guard: guard,
    }
}

/// What the calling thread logs at info and above while the guard lives,
/// the way the proxy writes it: no time, no target.
fn capture_logs() -> (
    tracing::subscriber::DefaultGuard,
    Arc<std::sync::Mutex<Vec<u8>>>,
) {
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let w = Arc::clone(&log);
    let sub = tracing_subscriber::fmt()
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer(move || Buf(Arc::clone(&w)))
        .finish();
    (tracing::subscriber::set_default(sub), log)
}

/// Who runs a line in [`Snap::run`].
#[derive(Clone, Copy)]
enum By {
    Console,
    Player(usize),
}

struct Snap {
    out: String,
    /// Replaced by `<name>` in the file: temporary paths, ports, versions.
    vary: Vec<(String, &'static str)>,
}

impl Snap {
    fn component(&mut self, prefix: &str, c: &Component, player: bool) {
        let _ = writeln!(self.out, "{prefix}{}", c.plain_text());
        if player {
            let _ = writeln!(self.out, "{prefix}  {}", c.to_json(TextFormat::V770));
        }
    }

    fn cmd(&mut self, who: &str, cmd: &SessionCmd) {
        match cmd {
            SessionCmd::Message(c) => self.component(&format!("  -> {who}: "), c, true),
            SessionCmd::Connect { server, quiet } => {
                let _ = writeln!(self.out, "  -> {who}: connect {server} quiet={quiet}");
            }
            other => {
                let _ = writeln!(self.out, "  -> {who}: {other:?}");
            }
        }
    }

    /// Runs `line` as `by` the way the console and a session do: the proxy's
    /// own commands first, then the plugin host. What the command logs at
    /// info and above follows its reply. `late` messages are waited for (the
    /// player's, the console's go to the log).
    async fn run(
        &mut self,
        proxy: &Arc<Proxy>,
        players: &mut [Online],
        by: By,
        line: &str,
        late: usize,
    ) {
        let rt = proxy.runtime();
        let (label, source, player) = match by {
            By::Console => ("console".to_string(), Source::Console, false),
            By::Player(i) => (
                players[i].name.to_string(),
                Source::Player {
                    id: players[i].id,
                    server: Some("lobby"),
                },
                true,
            ),
        };
        let _ = writeln!(self.out, "\n== {label}: {line}");
        let (logs, log) = capture_logs();
        let run = commands::run(proxy, &rt, &source, line);
        let host = match (&run, proxy.plugins.get()) {
            (None, Some(p)) => match by {
                By::Console => p.console(line),
                By::Player(i) => p.command(players[i].id, line),
            },
            _ => None,
        };
        drop(logs);
        match run {
            Some(reply) => {
                for l in &reply.lines {
                    self.component("  ", l, player);
                }
                if let Some(to) = reply.connect {
                    let _ = writeln!(self.out, "  connect: {to}");
                }
            }
            None => match host {
                Some(lines) => {
                    let _ = writeln!(self.out, "  (plugin host)");
                    for l in &lines {
                        self.component("  ", l, player);
                    }
                }
                None => {
                    let _ = writeln!(self.out, "  (not a proxy command)");
                }
            },
        }
        let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
        for l in log.lines() {
            let _ = writeln!(self.out, "  log: {}", l.trim_start());
        }
        if let By::Player(i) = by {
            for _ in 0..late {
                let cmd = tokio::time::timeout(WAIT, players[i].rx.recv())
                    .await
                    .unwrap_or_else(|_| panic!("{line}: no late answer"))
                    .unwrap();
                let name = players[i].name;
                self.cmd(name, &cmd);
            }
        }
        for p in players.iter_mut() {
            while let Ok(cmd) = p.rx.try_recv() {
                let name = p.name;
                self.cmd(name, &cmd);
            }
        }
    }

    fn check(self, file: &str) {
        let mut text = self.out;
        for (from, to) in &self.vary {
            text = text.replace(from.as_str(), to);
        }
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots")
            .join(file);
        if std::env::var_os("PUMBO_SNAPSHOT_WRITE").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
            return;
        }
        let want = std::fs::read_to_string(&path).unwrap_or_default();
        if want != text {
            let new = path.with_extension("txt.new");
            std::fs::write(&new, &text).unwrap();
            let at = want
                .lines()
                .zip(text.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(want.lines().count().min(text.lines().count()));
            panic!(
                "command replies changed at line {} (new file: {}):\n- {}\n+ {}",
                at + 1,
                new.display(),
                want.lines().nth(at).unwrap_or_default(),
                text.lines().nth(at).unwrap_or_default()
            );
        }
    }
}

async fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < WAIT, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// `/prox claim` on a fresh network: no operator, no server.
#[tokio::test(flavor = "multi_thread")]
async fn claim_replies_stay_the_same() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("prox-claim-replies-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n";
    let file = dir.join("pumboprox.yml");
    std::fs::write(&file, config).unwrap();
    let (proxy, _) = common::start_proxy_at(config, Some(file.clone())).await;
    let mut snap = Snap {
        out: String::new(),
        vary: vec![
            (dir.display().to_string(), "<dir>"),
            (env!("CARGO_PKG_VERSION").to_string(), "<version>"),
        ],
    };
    let premium = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
    let mut players = vec![
        join(&proxy, "Offline", pumbo_identity::offline_uuid("Offline")).await,
        join(&proxy, "Notch", premium).await,
        join(
            &proxy,
            "Late",
            Uuid::from_u128(0x1234_5678_9abc_4def_8123_4567_89ab_cdef),
        )
        .await,
    ];
    use By::{Console as C, Player as P};
    snap.run(&proxy, &mut players, C, "prox claim", 0).await;
    snap.run(&proxy, &mut players, P(1), "prox claim", 0).await;
    let code = commands::claim_code(&proxy).unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    snap.vary.push((code.clone(), "<code>"));
    snap.vary.push((wrong.to_string(), "<wrong>"));
    let cases: Vec<(By, String)> = vec![
        (P(0), "prox".into()),
        (P(0), "prox claim".into()),
        (P(0), format!("prox claim {code}")),
        (P(1), "prox".into()),
        (P(1), "prox help".into()),
        (P(1), "prox claim".into()),
        (P(1), format!("prox claim {wrong}")),
        (C, "prox claim".into()),
    ];
    for (by, line) in &cases {
        snap.run(&proxy, &mut players, *by, line, 0).await;
    }
    // A claim that cannot be saved keeps the code.
    let moved = dir.join("pumboprox.yml.away");
    std::fs::rename(&file, &moved).unwrap();
    snap.run(&proxy, &mut players, P(1), &format!("prox claim {code}"), 0)
        .await;
    std::fs::rename(&moved, &file).unwrap();
    let cases: Vec<(By, String)> = vec![
        (P(1), format!("prox claim {code}")),
        (P(1), "prox claim".into()),
        (P(2), format!("prox claim {code}")),
    ];
    for (by, line) in &cases {
        snap.run(&proxy, &mut players, *by, line, 0).await;
    }
    // Too many wrong codes end the code.
    let _ = std::fs::write(dir.join("pumboprox.yml"), config);
    proxy.reload().unwrap();
    let code = commands::claim_code(&proxy).unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    snap.vary.push((code.clone(), "<code>"));
    snap.vary.push((wrong.to_string(), "<wrong>"));
    for _ in 0..6 {
        snap.run(
            &proxy,
            &mut players,
            P(2),
            &format!("prox claim {wrong}"),
            0,
        )
        .await;
    }
    snap.run(&proxy, &mut players, P(2), "prox", 0).await;
    snap.check("claim_replies.txt");
    drop(players);
    proxy.stop();
}

mod proxy_commands;
