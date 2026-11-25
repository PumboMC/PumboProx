//! E4 end-to-end tests without external servers: `pumbo-testclient`'s
//! `Player` through the proxy to scripted backends (`forwarding = none` on
//! 127.0.0.1). Server switching, fallback, reconnect, keep-alives of a slow
//! next server, proxy commands and the command tree, chat cancelled with a
//! replacement `chat_ack`, plugin messages and `bungeecord:main`, resource
//! packs, cleanup before a switch, forced hosts.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../common/mod.rs"]
mod common;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{module, start_proxy};
use pumbo_nbt::Tag;
use pumbo_protocol::frame::FrameConfig;
use pumbo_protocol::packets::commands::{Commands, FLAG_EXECUTABLE, NODE_LITERAL, NODE_ROOT, Node};
use pumbo_protocol::packets::common::{
    ClientboundCustomPayload, CookieRequest, CookieResponse, CustomReportDetails, Disconnect,
    KeepAlive, ResourcePackPush, ResourcePackResponse, ServerLink, ServerLinkLabel, ServerLinks,
    ServerboundCustomPayload, Transfer,
};
use pumbo_protocol::packets::configuration::FinishConfiguration;
use pumbo_protocol::packets::login::{
    LoginAcknowledged, LoginCompression, LoginFinished, LoginStart,
};
use pumbo_protocol::packets::play::{
    BossAction, BossEvent, BundleDelimiter, Chat, ChatAck, ChatCommand, ChatCommandSigned,
    DialogRef, Login, ShowDialog, TabList,
};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::packets::world::{Sound, SoundRef};
use pumbo_protocol::packets::{self, Ctx, Packet};
use pumbo_protocol::types::{Reader, WriteExt};
use pumbo_protocol::{Direction, PacketKind, Phase, VersionModule};
use pumbo_prox::conn::Conn;
use pumbo_prox::messaging;
use pumbo_prox::server::ChatInput;
use pumbo_testclient::player::saw;
use pumbo_testclient::{JoinOptions, Player};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use uuid::Uuid;

const PROTOCOL: i32 = 777;
const WAIT: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------- backend

/// What a scripted backend sends.
#[derive(Debug, Clone, Default)]
struct Spec {
    name: &'static str,
    compression: Option<i32>,
    /// Resource pack pushed in configuration (id, hash).
    pack: Option<(Uuid, &'static str)>,
    /// Bytes of a plugin message sent in configuration.
    config_bulk: usize,
    /// Keep-alives every 300 ms in configuration for this long; each must
    /// be answered within 1 s or the backend kicks.
    slow_config: Duration,
    /// Literal commands of its tree; `None` sends no tree.
    commands: Option<Vec<&'static str>>,
    /// Sent in play after login.
    play_extras: bool,
    /// A sound every 10 ms in play.
    noisy: bool,
    /// A sound right before its play `login`, as Pumpkin 0.2.0 can send one.
    sound_before_login: bool,
    /// A `transfer` to this host and port instead of finishing configuration.
    config_transfer: Option<(String, i32)>,
    /// Asks for this cookie in the login.
    login_cookie: Option<&'static str>,
}

/// Commands from the test to the backend's latest connection.
#[derive(Debug)]
enum Ctl {
    Kick(&'static str),
    Close,
    Payload(&'static str, Vec<u8>),
    Bundle,
    Transfer(String, i32),
    /// Server links and report details in play.
    Links,
    StoreCookie(&'static str, Vec<u8>),
    CookieRequest(&'static str),
}

#[derive(Debug, Default)]
struct Log {
    joins: usize,
    online: HashSet<Uuid>,
    duplicates: usize,
    client_information: usize,
    brands: Vec<String>,
    chats: Vec<String>,
    acks: Vec<i32>,
    commands: Vec<String>,
    signed: Vec<String>,
    payloads: Vec<(String, Vec<u8>)>,
    pack_statuses: Vec<(Uuid, i32)>,
    missed_keep_alives: usize,
    /// Cookie answers, in the login and later.
    cookies: Vec<(String, Option<Vec<u8>>)>,
    config_keep_alives: usize,
    ctl: Vec<mpsc::UnboundedSender<Ctl>>,
}

#[derive(Clone)]
struct Backend {
    addr: SocketAddr,
    log: Arc<Mutex<Log>>,
}

impl Backend {
    async fn start(spec: Spec) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(Mutex::new(Log::default()));
        let l = log.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (spec, log) = (spec.clone(), l.clone());
                tokio::spawn(async move {
                    let mut id = None;
                    let r = serve(stream, &spec, &log, &mut id).await;
                    if let Some(id) = id {
                        log.lock().unwrap().online.remove(&id);
                    }
                    let _ = r;
                });
            }
        });
        Self { addr, log }
    }

    fn ctl(&self, c: Ctl) {
        let tx = self.log.lock().unwrap().ctl.last().cloned().unwrap();
        tx.send(c).unwrap();
    }

    fn with<T>(&self, f: impl FnOnce(&Log) -> T) -> T {
        f(&self.log.lock().unwrap())
    }
}

fn send<P: Packet>(c: &mut Conn, m: &dyn VersionModule, phase: Phase, p: &P) {
    let id = m.packet_id(phase, Direction::Clientbound, P::KIND).unwrap();
    let payload = packets::encode(p, &Ctx::new(m, Direction::Clientbound)).unwrap();
    c.queue(id, &payload).unwrap();
}

fn decode<P: Packet>(m: &dyn VersionModule, payload: &[u8]) -> P {
    packets::decode(payload, &Ctx::new(m, Direction::Serverbound)).unwrap()
}

fn text(s: &str) -> Tag {
    Tag::String(s.into())
}

fn tree(names: &[&str]) -> Commands {
    let mut nodes = vec![Node {
        flags: NODE_ROOT,
        children: Vec::new(),
        redirect: None,
        name: None,
        parser: None,
        suggestions: None,
    }];
    for n in names {
        let at = i32::try_from(nodes.len()).unwrap();
        nodes[0].children.push(at);
        nodes.push(Node {
            flags: NODE_LITERAL | FLAG_EXECUTABLE,
            children: Vec::new(),
            redirect: None,
            name: Some((*n).into()),
            parser: None,
            suggestions: None,
        });
    }
    Commands { nodes, root: 0 }
}

/// Records one serverbound packet; returns `false` on the client's
/// `finish_configuration` in configuration.
fn record(m: &dyn VersionModule, phase: Phase, id: i32, payload: &[u8], log: &Mutex<Log>) -> bool {
    let mut l = log.lock().unwrap();
    match m.packet_kind(phase, Direction::Serverbound, id) {
        Some(PacketKind::ClientInformation) => l.client_information += 1,
        Some(PacketKind::CustomPayload) => {
            let p: ServerboundCustomPayload = decode(m, payload);
            if p.channel == "minecraft:brand" {
                l.brands.push(Reader::new(&p.data).string(64).unwrap());
            } else {
                l.payloads.push((p.channel, p.data));
            }
        }
        Some(PacketKind::ResourcePack) => {
            let r: ResourcePackResponse = decode(m, payload);
            l.pack_statuses.push((r.id, r.result));
        }
        Some(PacketKind::Chat) => {
            let c: Chat = decode(m, payload);
            l.chats.push(c.message);
        }
        Some(PacketKind::ChatAck) => {
            let a: ChatAck = decode(m, payload);
            l.acks.push(a.offset);
        }
        Some(PacketKind::ChatCommand) => {
            let c: ChatCommand = decode(m, payload);
            l.commands.push(c.command);
        }
        Some(PacketKind::ChatCommandSigned) => {
            let c: ChatCommandSigned = decode(m, payload);
            l.signed.push(c.command);
        }
        Some(PacketKind::CookieResponse) => {
            let c: CookieResponse = decode(m, payload);
            l.cookies.push((c.key, c.payload));
        }
        Some(PacketKind::FinishConfiguration) if phase == Phase::Configuration => return false,
        _ => {}
    }
    true
}

/// Seeds that tell the test's sounds apart.
const NOISE: i64 = 0x0001_d5ee;
const EARLY_SOUND: i64 = 0x00ea_71e5;

fn sound(seed: i64) -> Sound {
    Sound {
        sound: SoundRef::Id(1),
        category: 0,
        x: 0,
        y: 64,
        z: 0,
        volume: 1.0,
        pitch: 1.0,
        seed,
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

fn config(servers: &[(&str, &Backend)], extra: &str) -> String {
    let list: String = servers
        .iter()
        .map(|(n, b)| {
            format!(
                "  {n}: {{ address: \"{}\", protocol: {PROTOCOL} }}\n",
                b.addr
            )
        })
        .collect();
    let order: Vec<String> = servers.iter().map(|(n, _)| n.to_string()).collect();
    format!(
        r#"
listener:
  - bind: "127.0.0.1:0"

login:
  online-mode: false

forwarding:
  mode: none

servers:
{list}
routing:
  try: [{}]

limits:
  connections-per-ip-per-second: 100000
  concurrent-per-ip: 100000

switching:
  reconnect-cooldown-ms: 0
{extra}
"#,
        order.join(", ")
    )
}

async fn join(addr: SocketAddr, name: &str) -> Player {
    Player::join(addr, module(PROTOCOL), JoinOptions::new(name))
        .await
        .unwrap()
}

/// Waits for the next play login (a finished switch).
async fn next_login(p: &mut Player) {
    let n = p.logins.len();
    assert!(
        p.pump(WAIT, |p| p.logins.len() > n).await.unwrap(),
        "no new login: {:?} {:?}",
        p.disconnect,
        p.messages
    );
}

async fn message(p: &mut Player, needle: &str) -> bool {
    p.pump(WAIT, |p| p.messages.iter().any(|m| m.contains(needle)))
        .await
        .unwrap()
}

/// Pumps until the backend log satisfies `f`.
async fn until(p: &mut Player, b: &Backend, f: impl Fn(&Log) -> bool) -> bool {
    for _ in 0..100 {
        if b.with(&f) {
            return true;
        }
        let _ = p.pump(Duration::from_millis(100), |_| false).await;
    }
    false
}

fn spec(name: &'static str) -> Spec {
    Spec {
        name,
        compression: Some(256),
        ..Spec::default()
    }
}

fn transfers(p: &Player) -> usize {
    p.kinds
        .iter()
        .filter(|(_, k)| *k == PacketKind::Transfer)
        .count()
}

// ---------------------------------------------------------------- tests

mod commands;
mod routing;
mod serve;
mod server_state;

use serve::serve;
