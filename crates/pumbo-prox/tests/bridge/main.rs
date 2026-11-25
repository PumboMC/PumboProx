//! PumboBridge, proxy side, against a fake bridge and fake backends: the
//! handshake, pairing by status ping, the `pumbo:bridge` service (access,
//! `no-bridge`, `unsupported`, `timeout`, `disconnected`), held teleports,
//! attacks (wrong key, replayed frame), and permission sets and exports
//! from the plugin host.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pumbo_bridge_proto::api::{self, GameMode};
use pumbo_bridge_proto::wire::{self, Codec, Msg, Side};
use pumbo_bridge_proto::{err, method};
use pumbo_core::profile::GameProfile;
use pumbo_host::wit::services::ServiceError;
use pumbo_prox::bridge::{Bridge, Tp};
use pumbo_prox::config::Config;
use pumbo_prox::plugins::Plugins;
use pumbo_prox::server::Proxy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use uuid::Uuid;

const CAPS: &[&str] = &["teleport", "set-gamemode", "q-server", "perm-set"];

/// A backend that only records the host names of status pings.
async fn fake_backend() -> (SocketAddr, mpsc::UnboundedReceiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 512];
                let n = s.read(&mut buf).await.unwrap_or(0);
                if let Some(host) = handshake_host(&buf[..n]) {
                    let _ = tx.send(host);
                }
            });
        }
    });
    (addr, rx)
}

fn varint(b: &[u8], i: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for shift in (0..35).step_by(7) {
        let x = *b.get(*i)?;
        *i += 1;
        v |= u32::from(x & 0x7f) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn handshake_host(b: &[u8]) -> Option<String> {
    let mut i = 0;
    varint(b, &mut i)?; // length
    varint(b, &mut i)?; // id
    varint(b, &mut i)?; // protocol
    let n = varint(b, &mut i)? as usize;
    String::from_utf8(b.get(i..i + n)?.to_vec()).ok()
}

struct FakeBridge {
    sock: TcpStream,
    codec: Codec,
    buf: Vec<u8>,
    /// Messages read by `alive_during`, for `recv`.
    pending: std::collections::VecDeque<Msg>,
}

impl FakeBridge {
    /// Connects and runs the handshake; `Err` when the proxy refuses.
    async fn connect(addr: SocketAddr, key: &wire::Key) -> Result<FakeBridge, String> {
        Self::handshake(TcpStream::connect(addr).await.unwrap(), key).await
    }

    /// `connect` with a small receive buffer, so the proxy's writes block
    /// soon once the bridge stops reading.
    async fn connect_small(addr: SocketAddr, key: &wire::Key) -> FakeBridge {
        let sock = tokio::net::TcpSocket::new_v4().unwrap();
        sock.set_recv_buffer_size(2048).unwrap();
        Self::handshake(sock.connect(addr).await.unwrap(), key)
            .await
            .unwrap()
    }

    async fn handshake(sock: TcpStream, key: &wire::Key) -> Result<FakeBridge, String> {
        let mut b = FakeBridge {
            sock,
            codec: Codec::new(Side::Bridge),
            buf: Vec::new(),
            pending: std::collections::VecDeque::new(),
        };
        let nb = [7u8; 32];
        let instance = [9u8; 16];
        b.send(&Msg::Hello {
            proto: pumbo_bridge_proto::PROTO,
            bridge: "0.1.0-test".into(),
            pumpkin: "0.2.0".into(),
            mc: "26.3".into(),
            instance,
            nb,
        })
        .await;
        let Some(Msg::Challenge { np, proof }) = b.recv().await else {
            return Err("no challenge".into());
        };
        // A real bridge stops here on a wrong proof (fake proxy); the test
        // bridge with a wrong key goes on to see the proxy refuse it.
        let _proxy_ok = wire::check_proxy_proof(key, &nb, &np, &instance, &proof);
        b.send(&Msg::Auth {
            proof: wire::bridge_proof(key, &np, &nb, &instance),
        })
        .await;
        b.codec.set_key(wire::session_key(key, &nb, &np));
        b.send(&Msg::Info {
            caps: CAPS.iter().map(|s| s.to_string()).collect(),
            catalog: vec!["minecraft:command.gamemode".into()],
        })
        .await;
        Ok(b)
    }

    async fn send(&mut self, m: &Msg) {
        let f = self.codec.encode(m).unwrap();
        let _ = self.sock.write_all(&f).await;
    }

    /// The next message other than a ping; `None` when the proxy closed.
    async fn recv(&mut self) -> Option<Msg> {
        if let Some(m) = self.pending.pop_front() {
            return Some(m);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Some((m, n)) = self.codec.decode(&self.buf).ok()? {
                self.buf.drain(..n);
                if m == Msg::Ping {
                    self.send(&Msg::Pong).await;
                    continue;
                }
                return Some(m);
            }
            let r = tokio::time::timeout_at(deadline, self.sock.read_buf(&mut self.buf)).await;
            match r {
                Ok(Ok(n)) if n > 0 => {}
                _ => return None,
            }
        }
    }

    /// The next message as it comes, pings included; `None` when the proxy closed.
    async fn next_raw(&mut self) -> Option<Msg> {
        loop {
            if let Some((m, n)) = self.codec.decode(&self.buf).ok()? {
                self.buf.drain(..n);
                return Some(m);
            }
            match self.sock.read_buf(&mut self.buf).await {
                Ok(n) if n > 0 => {}
                _ => return None,
            }
        }
    }

    /// Runs `work` while answering the proxy's pings, as a real bridge does
    /// from its own task; other messages wait for `recv`. A slow step (a
    /// plugin reload on a busy runner) would otherwise leave the link silent
    /// past the proxy's 15 s, and the proxy drops it.
    async fn alive_during<T>(&mut self, work: impl std::future::Future<Output = T>) -> T {
        tokio::pin!(work);
        loop {
            tokio::select! {
                out = &mut work => return out,
                m = self.next_raw() => match m {
                    Some(Msg::Ping) => self.send(&Msg::Pong).await,
                    Some(m) => self.pending.push_back(m),
                    None => return work.await,
                },
            }
        }
    }

    /// Answers the pairing ping seen by `backend` and waits for `welcome`.
    async fn pair(&mut self, backend: &mut mpsc::UnboundedReceiver<String>) -> String {
        let host = tokio::time::timeout(Duration::from_secs(5), backend.recv())
            .await
            .unwrap()
            .unwrap();
        let nonce = wire::ping_nonce(&host).unwrap().to_string();
        self.send(&Msg::Seen { nonce }).await;
        match self.recv().await {
            Some(Msg::Welcome { server, .. }) => {
                self.send(&Msg::Sync {
                    players: Vec::new(),
                    worlds: Vec::new(),
                })
                .await;
                server
            }
            other => panic!("expected welcome, got {other:?}"),
        }
    }

    /// The next command (skipping `perm-set` and `perms-export` from the proxy).
    async fn command(&mut self) -> Option<(u64, String, ciborium::Value)> {
        loop {
            match self.recv().await? {
                Msg::Cmd { method, .. }
                    if method == method::PERM_SET || method == method::PERMS_EXPORT => {}
                Msg::Cmd { id, method, args } => return Some((id, method, args)),
                _ => {}
            }
        }
    }

    /// The next `perm-set` or `perms-export` (`method`), skipping the rest;
    /// `None` when none comes within `ms`.
    async fn next_of(&mut self, method: &str, ms: u64) -> Option<ciborium::Value> {
        let wait = async {
            loop {
                match self.recv().await? {
                    Msg::Cmd {
                        method: m, args, ..
                    } if m == method => return Some(args),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_millis(ms), wait)
            .await
            .ok()
            .flatten()
    }

    async fn perm_set(&mut self) -> Option<api::PermSet> {
        let v = self.next_of(method::PERM_SET, 2000).await?;
        Some(v.deserialized().unwrap())
    }

    async fn export(&mut self) -> Option<String> {
        let v = self.next_of(method::PERMS_EXPORT, 5000).await?;
        Some(v.deserialized::<api::PermsExport>().unwrap().data)
    }

    async fn join(&mut self, player: Uuid) {
        self.send(&Msg::Ev {
            ev: wire::Event::Join {
                player,
                name: "Steve".into(),
                pos: api::Pos {
                    world: "minecraft:overworld".into(),
                    x: 0.0,
                    y: 64.0,
                    z: 0.0,
                    yaw: None,
                    pitch: None,
                },
            },
        })
        .await;
    }

    async fn ok(&mut self, id: u64) {
        self.send(&Msg::Res {
            id,
            ok: Some(ciborium::Value::Null),
            err: None,
            detail: None,
        })
        .await;
    }
}

struct Setup {
    proxy: Arc<Proxy>,
    bridge: Arc<Bridge>,
    addr: SocketAddr,
    key: wire::Key,
    lobby: mpsc::UnboundedReceiver<String>,
    survival: mpsc::UnboundedReceiver<String>,
}

async fn setup(tag: &str, timeout_ms: u64) -> Setup {
    setup_with(tag, timeout_ms, None).await
}

/// `setup` with the plugin host started from the same config, as the proxy
/// does: `extra` adds to the config (`plugins:`, `permissions:`).
async fn setup_with(tag: &str, timeout_ms: u64, extra: Option<&str>) -> Setup {
    setup_bridge(tag, &format!("  command-timeout-ms: {timeout_ms}\n"), extra).await
}

/// `setup_with` where `bridge` holds the keys of the `bridge` section other
/// than `enabled`, `listen` and `key-file`.
async fn setup_bridge(tag: &str, bridge: &str, extra: Option<&str>) -> Setup {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-bridge-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let key_file = dir.join("bridge.key");
    let _ = std::fs::remove_file(&key_file);
    let (lobby_addr, lobby) = fake_backend().await;
    let (survival_addr, survival) = fake_backend().await;
    let (creative_addr, _creative) = fake_backend().await;
    let text = format!(
        r#"
listener:
  - bind: "127.0.0.1:0"
forwarding:
  mode: none
servers:
  lobby: {{ address: "{lobby_addr}" }}
  survival: {{ address: "{survival_addr}" }}
  creative: {{ address: "{creative_addr}" }}
bridge:
  enabled: true
  listen: "127.0.0.1:0"
  key-file: {key:?}
{bridge}"#,
        key = key_file.display().to_string()
    ) + extra.unwrap_or_default();
    let path = dir.join("pumboprox.yml");
    std::fs::write(&path, &text).unwrap();
    let cfg = Config::parse(&text).unwrap();
    let proxy = Proxy::new(cfg.clone(), Some(path)).unwrap();
    let bridge = Bridge::new(&proxy, cfg.bridge.clone()).unwrap();
    proxy.bridge.set(bridge.clone()).unwrap();
    if extra.is_some() {
        let plugins = Plugins::start(&text, &proxy, vec![bridge.native()])
            .await
            .unwrap()
            .unwrap();
        assert!(proxy.plugins.set(plugins).is_ok());
    }
    let addr = bridge.start().await.unwrap();
    let key = wire::parse_key(&std::fs::read_to_string(&key_file).unwrap()).unwrap();
    Setup {
        proxy,
        bridge,
        addr,
        key,
        lobby,
        survival,
    }
}

async fn call<T: serde::Serialize>(
    b: &Arc<Bridge>,
    caller: &str,
    m: &str,
    args: &T,
) -> Result<Vec<u8>, ServiceError> {
    let mut payload = Vec::new();
    ciborium::into_writer(args, &mut payload).unwrap();
    b.native()
        .provider
        .call(caller.into(), m.into(), payload)
        .await
}

fn rejected(r: &Result<Vec<u8>, ServiceError>) -> String {
    match r {
        Err(ServiceError::Rejected(c)) => c.clone(),
        other => format!("{other:?}"),
    }
}

/// The log of this test binary so far.
fn logs() -> String {
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    let log = LOG.get_or_init(|| {
        let log = Arc::new(Mutex::new(Vec::new()));
        let w = Arc::clone(&log);
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || Buf(Arc::clone(&w)))
            .init();
        log
    });
    String::from_utf8_lossy(&log.lock().unwrap()).into_owned()
}

/// Waits up to 2 s for a line containing `text` in the log.
async fn logged(text: &str) -> bool {
    for _ in 0..100 {
        if logs().contains(text) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

fn gamemode(server: &str) -> api::SetGamemode {
    api::SetGamemode {
        player: Uuid::from_u128(1),
        mode: GameMode::Creative,
        server: Some(server.into()),
    }
}

mod permissions;
mod service;
