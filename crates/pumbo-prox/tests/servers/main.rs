//! Servers from the proxy with a stand-in for Pumpkin (`tests/fake-pumpkin`,
//! forwarding to a scripted backend): `prox server new` puts the server in
//! the server list, a player switches to it with `/server`, a killed server
//! comes back, `delete` takes it off the list, and the servers stop with the
//! proxy.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::{backend, module};
use pumbo_prox::commands::{self, Source};
use pumbo_prox::server::Proxy;
use pumbo_servers::State;
use pumbo_testclient::{JoinOptions, Player};

const TAG: &str = "0.2.0+26.3-26.51";
const WAIT: Duration = Duration::from_secs(15);

fn fake_bin() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/fake-pumpkin");
        let ok = Command::new(env!("CARGO"))
            .current_dir(&root)
            .args(["build", "--locked", "-p", "fake-pumpkin", "--target-dir"])
            .arg(&target)
            .status()
            .unwrap()
            .success();
        assert!(ok, "cargo build -p fake-pumpkin");
        target.join("debug/fake-pumpkin")
    })
    .clone()
}

/// A proxy with `lobby` (a scripted backend) and servers from the proxy on
/// ten free ports; the stand-in is Pumpkin `TAG`.
async fn proxy(tag: &str, operator: &str) -> (Arc<Proxy>, std::net::SocketAddr, PathBuf, String) {
    proxy_with(tag, operator, None).await
}

/// [`proxy`] with Pumpkin releases from `releases` and downloads from the game.
async fn proxy_with(
    tag: &str,
    operator: &str,
    releases: Option<&str>,
) -> (Arc<Proxy>, std::net::SocketAddr, PathBuf, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("prox-servers-{tag}-{}", std::process::id()));
    let version = dir.join("versions/pumpkin").join(TAG);
    std::fs::create_dir_all(&version).unwrap();
    std::fs::copy(fake_bin(), version.join("pumpkin")).unwrap();
    let (lobby, _) = backend().await;
    let op = pumbo_identity::offline_uuid(operator);
    let config = format!(
        "listener:\n  - bind: \"127.0.0.1:0\"\nlogin:\n  online-mode: false\nforwarding:\n  mode: none\n\
         servers:\n  lobby: {{ address: \"{lobby}\" }}\nrouting:\n  try: [lobby]\n\
         commands:\n  operators: [\"{op}\"]\n\
         limits:\n  connections-per-ip-per-second: 1000\n  concurrent-per-ip: 1000\n\
         managed-servers:\n  enabled: true\n  dir: \"{d}/servers\"\n  versions-dir: \"{d}/versions\"\n  \
         ports: {}\n  stop-timeout-secs: 5\n  download-from-game: {}\n  \
         templates:\n    default: {{ autostart: false, restart-on-crash: 2 }}\n",
        common::ephemeral_ports(),
        releases.is_some(),
        d = common::toml_path(&dir),
    );
    // On disk: `/prox route` writes it and reloads.
    let file = dir.join("pumboprox.yml");
    std::fs::write(&file, format!("# Test network\n{config}")).unwrap();
    let (proxy, addr) = common::start_proxy_at(&config, Some(file)).await;
    match releases {
        Some(api) => {
            let sources: Vec<Arc<dyn pumbo_servers::Source>> =
                vec![Arc::new(pumbo_engines::pumpkin::Pumpkin::with_api(api))];
            pumbo_prox::servers::start_with(&proxy, sources).unwrap();
        }
        None => pumbo_prox::servers::start(&proxy).unwrap(),
    }
    (proxy, addr, dir.join("servers"), lobby.to_string())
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

fn console(proxy: &Arc<Proxy>, line: &str) -> Vec<String> {
    let rt = proxy.runtime();
    commands::run(proxy, &rt, &Source::Console, line)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.plain_text())
        .collect()
}

async fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "timed out: {what}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn pid(proxy: &Proxy, name: &str) -> Option<u32> {
    proxy
        .servers
        .get()?
        .list()
        .into_iter()
        .find(|s| s.name == name)?
        .pid
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A new server with the stand-in forwarding to `upstream`, telemetry off.
async fn new_server(proxy: &Arc<Proxy>, dir: &std::path::Path, name: &str, upstream: &str) {
    console(proxy, &format!("prox servers new {name} {TAG}"));
    wait("created", 10, || {
        proxy.runtime().backends.iter().any(|b| b.name == name)
    })
    .await;
    std::fs::write(dir.join(name).join("fake-upstream"), upstream).unwrap();
    let toml = dir.join(name).join("pumpkin.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(toml, format!("{text}\n[telemetry]\nenabled = false\n")).unwrap();
}

/// Tab completion of `text` as the client asks for it.
async fn suggest(p: &mut Player, id: i32, text: &str) -> Vec<String> {
    let before = p.suggestions.len();
    p.c.send(&pumbo_protocol::packets::play::CommandSuggestion {
        id,
        text: text.into(),
    })
    .await
    .unwrap();
    assert!(
        p.pump(WAIT, |p| p.suggestions.len() > before)
            .await
            .unwrap()
    );
    let last = p.suggestions.last().unwrap();
    assert_eq!(last.id, id);
    last.matches.iter().map(|m| m.text.clone()).collect()
}

/// No colour codes or style tags left in what people read.
fn clean(text: &str) {
    for bad in [
        "&a", "&c", "&e", "&7", "&f", "<ok>", "<err>", "<v>", "<s>", "<c>", "<warn>",
    ] {
        assert!(!text.contains(bad), "{bad} in {text:?}");
    }
}

mod downloads;
mod lifecycle;
mod server_commands;
