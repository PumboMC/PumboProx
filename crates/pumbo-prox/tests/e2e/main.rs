//! End-to-end tests of the proxy without external servers: `pumbo-testclient`
//! as the player, a scripted backend that checks modern forwarding,
//! and a fake Mojang API (test builds only, feature `test-endpoints`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::hmac;
use common::{
    TEXTURES, fake_mojang, module, premium_uuid, secret_file, start_proxy, start_proxy_at,
    toml_path,
};
use pumbo_protocol::frame::FrameConfig;
use pumbo_protocol::packets::common::{ClientInformation, GameProfile, KeepAlive, Pong};
use pumbo_protocol::packets::configuration::FinishConfiguration;
use pumbo_protocol::packets::login::{
    CustomQuery, CustomQueryAnswer, LoginAcknowledged, LoginCompression, LoginDisconnect,
    LoginFinished, LoginStart,
};
use pumbo_protocol::packets::play::{CommandSuggestion, Login};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::packets::world::ClientTickEnd;
use pumbo_protocol::packets::{self, Ctx, Packet};
use pumbo_protocol::types::{Reader, WriteExt};
use pumbo_protocol::{Direction, PacketKind, Phase, VersionModule};
use pumbo_prox::conn::Conn;
use pumbo_testclient::{Client, ClientError, Ending, SessionOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

const SECRET: &str = "e3-test-secret-0123456789abcdef";

/// Waits until `f` holds, failing after 30 s.
async fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// ---------------------------------------------------------------- backend

#[derive(Debug, Clone)]
struct Forwarded {
    version: i32,
    ip: String,
    uuid: Uuid,
    name: String,
    properties: Vec<(String, String, Option<String>)>,
}

#[derive(Debug, Default)]
struct BackendLog {
    forwarded: Vec<Forwarded>,
    rejected: Vec<String>,
    keep_alive_answers: Vec<i64>,
    unknown_keep_alives: Vec<i64>,
    suggestions: usize,
    tick_ends: usize,
    in_play: usize,
}

#[derive(Debug, Clone)]
struct BackendOpts {
    secret: String,
    /// Ask for forwarding (`velocity:player_info`).
    ask: bool,
    compression: Option<i32>,
    keep_alive_every: Duration,
    /// Play frames `(id, payload)` sent right after the play `login`.
    play: Vec<(i32, Vec<u8>)>,
    /// Stops reading in play (keeps sending keep-alives).
    deaf: bool,
}

impl Default for BackendOpts {
    fn default() -> Self {
        Self {
            secret: SECRET.into(),
            ask: true,
            compression: Some(256),
            keep_alive_every: Duration::from_millis(300),
            play: Vec::new(),
            deaf: false,
        }
    }
}

fn verify_forwarding(secret: &str, data: &[u8]) -> Result<Forwarded, String> {
    let (sig, rest) = data.split_at_checked(32).ok_or("short answer")?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    hmac::verify(&key, rest, sig).map_err(|_| "bad signature".to_string())?;
    let mut r = Reader::new(rest);
    let e = |e: pumbo_protocol::types::DecodeError| e.to_string();
    let version = r.varint().map_err(e)?;
    let ip = r.string(255).map_err(e)?;
    let uuid = r.uuid().map_err(e)?;
    let name = r.string(16).map_err(e)?;
    let n = r.varint().map_err(e)?;
    let mut properties = Vec::new();
    for _ in 0..n {
        let k = r.string(64).map_err(e)?;
        let v = r.string(32767).map_err(e)?;
        let s = r.option(|r| r.string(1024)).map_err(e)?;
        properties.push((k, v, s));
    }
    Ok(Forwarded {
        version,
        ip,
        uuid,
        name,
        properties,
    })
}

fn send<P: Packet>(c: &mut Conn, m: &dyn VersionModule, phase: Phase, p: &P) {
    let id = m.packet_id(phase, Direction::Clientbound, P::KIND).unwrap();
    let payload = packets::encode(p, &Ctx::new(m, Direction::Clientbound)).unwrap();
    c.queue(id, &payload).unwrap();
}

fn decode<P: Packet>(m: &dyn VersionModule, payload: &[u8]) -> P {
    packets::decode(payload, &Ctx::new(m, Direction::Serverbound)).unwrap()
}

async fn fake_backend(opts: BackendOpts) -> (SocketAddr, Arc<Mutex<BackendLog>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(BackendLog::default()));
    let l = log.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (opts, log) = (opts.clone(), l.clone());
            tokio::spawn(async move {
                let _ = serve_backend(stream, opts, log).await;
            });
        }
    });
    (addr, log)
}

async fn serve_backend(
    stream: TcpStream,
    opts: BackendOpts,
    log: Arc<Mutex<BackendLog>>,
) -> Result<(), String> {
    let e = |e: pumbo_prox::conn::ConnError| e.to_string();
    let mut c = Conn::new(
        Box::pin(stream),
        FrameConfig::from_client(),
        FrameConfig::from_backend(),
    );
    let (f, _) = c.read_frame().await.map_err(e)?;
    let hs: Intention = decode(&*module(777), &f.payload);
    let m = module(hs.protocol);
    let m = &*m;
    let (f, _) = c.read_frame().await.map_err(e)?;
    let start: LoginStart = decode(m, &f.payload);
    let mut profile = GameProfile {
        id: start.uuid,
        name: start.name,
        properties: Vec::new(),
    };
    if opts.ask {
        send(
            &mut c,
            m,
            Phase::Login,
            &CustomQuery {
                message_id: 7,
                channel: "velocity:player_info".into(),
                data: vec![4],
            },
        );
        c.flush().await.map_err(e)?;
        let (f, _) = c.read_frame().await.map_err(e)?;
        let answer: CustomQueryAnswer = decode(m, &f.payload);
        let checked = answer
            .data
            .ok_or_else(|| "not understood".to_string())
            .and_then(|d| verify_forwarding(&opts.secret, &d));
        let fwd = match checked {
            Ok(fwd) => fwd,
            Err(why) => {
                log.lock().unwrap().rejected.push(why.clone());
                send(
                    &mut c,
                    m,
                    Phase::Login,
                    &LoginDisconnect {
                        reason_json: format!("{{\"text\":\"{why}\"}}"),
                    },
                );
                c.flush().await.map_err(e)?;
                return Ok(());
            }
        };
        profile.id = fwd.uuid;
        profile.name = fwd.name.clone();
        log.lock().unwrap().forwarded.push(fwd);
    }
    if let Some(t) = opts.compression {
        send(&mut c, m, Phase::Login, &LoginCompression { threshold: t });
        c.flush().await.map_err(e)?;
        c.set_compression(t);
    }
    send(
        &mut c,
        m,
        Phase::Login,
        &LoginFinished {
            profile,
            strict_error_handling: true,
            session_id: Some(Uuid::nil()),
        },
    );
    c.flush().await.map_err(e)?;
    let (f, _) = c.read_frame().await.map_err(e)?;
    let _: LoginAcknowledged = decode(m, &f.payload);
    send(&mut c, m, Phase::Configuration, &KeepAlive { id: 1 });
    send(&mut c, m, Phase::Configuration, &FinishConfiguration);
    c.flush().await.map_err(e)?;
    loop {
        let (f, _) = c.read_frame().await.map_err(e)?;
        match m.packet_kind(Phase::Configuration, Direction::Serverbound, f.id) {
            Some(PacketKind::KeepAlive) => {
                let k: KeepAlive = decode(m, &f.payload);
                log.lock().unwrap().keep_alive_answers.push(k.id);
            }
            Some(PacketKind::FinishConfiguration) => break,
            _ => {}
        }
    }
    send(&mut c, m, Phase::Play, &play_login());
    for (id, payload) in &opts.play {
        c.queue(*id, payload).unwrap();
    }
    c.flush().await.map_err(e)?;
    log.lock().unwrap().in_play += 1;
    let mut sent: Vec<i64> = Vec::new();
    let mut tick = tokio::time::interval(opts.keep_alive_every);
    let mut next = 100;
    loop {
        tokio::select! {
            r = c.fill(), if !opts.deaf => {
                r.map_err(e)?;
                while let Some((f, _)) = c.next_frame().map_err(|e| e.to_string())? {
                    match m.packet_kind(Phase::Play, Direction::Serverbound, f.id) {
                        Some(PacketKind::KeepAlive) => {
                            let k: KeepAlive = decode(m, &f.payload);
                            let mut l = log.lock().unwrap();
                            if sent.contains(&k.id) { l.keep_alive_answers.push(k.id) } else { l.unknown_keep_alives.push(k.id) }
                        }
                        Some(PacketKind::CommandSuggestion) => log.lock().unwrap().suggestions += 1,
                        Some(PacketKind::ClientTickEnd) => log.lock().unwrap().tick_ends += 1,
                        _ => {}
                    }
                }
            }
            _ = tick.tick() => {
                next += 1;
                sent.push(next);
                send(&mut c, m, Phase::Play, &KeepAlive { id: next });
                c.flush().await.map_err(e)?;
            }
        }
    }
}

fn play_login() -> Login {
    Login {
        entity_id: 1,
        hardcore: false,
        dimensions: vec!["minecraft:overworld".into()],
        max_players: 20,
        view_distance: 2,
        simulation_distance: 2,
        reduced_debug_info: false,
        respawn_screen: true,
        limited_crafting: false,
        dimension_type: 0,
        dimension: "minecraft:overworld".into(),
        hashed_seed: 0,
        game_mode: 0,
        previous_game_mode: None,
        debug: false,
        flat: true,
        death_location: None,
        portal_cooldown: 0,
        sea_level: 63,
        online_mode: false,
        enforces_secure_chat: false,
    }
}

// ---------------------------------------------------------------- helpers

fn config(backend: SocketAddr, extra: &str) -> String {
    let secret = secret_file(&format!("{}", backend.port()), SECRET);
    format!(
        r#"
listener:
  - bind: "127.0.0.1:0"

login:
  online-mode: false

forwarding:
  mode: modern
  secret-file: "{}"

servers:
  lobby: {{ address: "{backend}", protocol: 777 }}

routing:
  try: [lobby]

limits:
  connections-per-ip-per-second: 100000
  concurrent-per-ip: 100000
  status-per-ip-per-second: 100000
{extra}
"#,
        toml_path(&secret)
    )
}

/// The listener takes PROXY headers from `cidr` (and requires them there).
fn with_proxy_protocol(cfg: &str, mode: &str, cidr: &str) -> String {
    cfg.replacen(
        "bind: \"127.0.0.1:0\"\n",
        &format!(
            "bind: \"127.0.0.1:0\"\n    proxy-protocol: {mode}\n    trusted-proxies: [\"{cidr}\"]\n"
        ),
        1,
    )
}

fn opts(name: &str) -> SessionOptions {
    SessionOptions {
        name: name.into(),
        script: false,
        idle: Duration::from_secs(1),
        ..SessionOptions::default()
    }
}

fn client_information() -> ClientInformation {
    ClientInformation {
        locale: "en_us".into(),
        view_distance: 2,
        chat_mode: 0,
        chat_colors: true,
        skin_parts: 0x7F,
        main_hand: 1,
        text_filtering: false,
        server_listing: true,
        particle_status: 0,
    }
}

/// Logs in through the proxy and returns the client in play.
async fn login_to_play(addr: SocketAddr, name: &str) -> Client {
    let mut c = Client::connect(addr, module(777)).await.unwrap();
    c.send(&Intention {
        protocol: 777,
        address: "localhost".into(),
        port: 25565,
        intent: 2,
    })
    .await
    .unwrap();
    c.phase = Phase::Login;
    c.send(&LoginStart {
        name: name.into(),
        uuid: Uuid::nil(),
    })
    .await
    .unwrap();
    loop {
        let (k, f) = c.recv().await.unwrap();
        match k {
            Some(PacketKind::LoginCompression) => {
                let p: LoginCompression = c.decode(&f).unwrap();
                c.set_compression(p.threshold);
            }
            Some(PacketKind::LoginFinished) => break,
            other => panic!("login: {other:?}"),
        }
    }
    c.send(&LoginAcknowledged).await.unwrap();
    c.phase = Phase::Configuration;
    c.send(&client_information()).await.unwrap();
    loop {
        let (k, f) = c.recv().await.unwrap();
        match k {
            Some(PacketKind::KeepAlive) => {
                let ka: KeepAlive = c.decode(&f).unwrap();
                c.send(&ka).await.unwrap();
            }
            Some(PacketKind::FinishConfiguration) => break,
            _ => {}
        }
    }
    c.send(&FinishConfiguration).await.unwrap();
    c.phase = Phase::Play;
    loop {
        let (k, _) = c.recv().await.unwrap();
        if k == Some(PacketKind::Login) {
            return c;
        }
    }
}

/// Reads until a disconnect (its text) or the end of the connection.
async fn wait_kick(c: &mut Client, within: Duration) -> Option<String> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match c.recv_within(left).await {
            Ok((Some(PacketKind::Disconnect), f)) => {
                let d: pumbo_protocol::packets::common::Disconnect = c.decode(&f).unwrap();
                return Some(
                    pumbo_text::Component::from_nbt(&d.reason)
                        .unwrap()
                        .plain_text(),
                );
            }
            Ok(_) => {}
            Err(ClientError::Closed) => return Some(String::new()),
            Err(_) => return None,
        }
    }
}

// ---------------------------------------------------------------- tests

mod limits;
mod login;
mod runtime;
