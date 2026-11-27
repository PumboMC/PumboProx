//! A player for proxy tests (plan E4): logs in, follows reconfigurations
//! (server switches), answers keep-alives, pings, known packs and resource
//! packs, and records what it saw. With a chat key it signs chat like the
//! vanilla client (chain index, last-seen window and checksum, §2.8).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pumbo_protocol::packets::commands::Commands;
use pumbo_protocol::packets::common::{
    ClientInformation, ClientboundCustomPayload, CookieRequest, CookieResponse, Disconnect,
    KeepAlive, Ping, Pong, ResourcePackPop, ResourcePackPush, ResourcePackResponse,
    ServerboundCustomPayload,
};
use pumbo_protocol::packets::configuration::{
    AcceptCodeOfConduct, FinishConfiguration, SelectKnownPacks,
};
use pumbo_protocol::packets::login::{
    EncryptionRequest, LoginAcknowledged, LoginCompression, LoginDisconnect, LoginStart,
};
use pumbo_protocol::packets::play::{
    BossAction, BossEvent, CommandSuggestions, ConfigurationAcknowledged, Login, SetTitleText,
    SystemChat, TabList,
};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::packets::world::{
    AcceptTeleportation, ChunkBatchFinished, ChunkBatchReceived, ClientTickEnd, ContainerSetSlot,
    LevelChunkWithLight, MOVE_ON_GROUND, MapItemData, MovePlayer, MovePlayerPos, MovePlayerPosRot,
    PlayerLoaded, PlayerPosition, Respawn,
};
use pumbo_protocol::types::WriteExt;
use pumbo_protocol::{Direction, PacketKind, Phase, RawFrame, VersionModule};
use uuid::Uuid;

use crate::client::{Client, ClientError};

mod chat;

pub use chat::ChatKey;
use chat::Signer;

/// How to join.
#[derive(Debug, Clone)]
pub struct JoinOptions {
    pub name: String,
    /// Host in the handshake (forced hosts).
    pub host: String,
    pub proxy_source: Option<SocketAddr>,
    pub brand: String,
    /// ID of `player_chat` in this protocol, to read other players' chat.
    pub player_chat_id: Option<i32>,
    /// Confirm the offered known packs (`false`: a client without packs,
    /// which gets the full registry data).
    pub known_packs: bool,
}

impl JoinOptions {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            host: "127.0.0.1".into(),
            proxy_source: None,
            brand: "vanilla".into(),
            player_chat_id: None,
            known_packs: true,
        }
    }
}

/// A connected player.
pub struct Player {
    pub c: Client,
    pub opts: JoinOptions,
    /// Play logins seen (one per server joined).
    pub logins: Vec<Login>,
    /// `start_configuration` packets answered.
    pub reconfigurations: u32,
    /// System messages, plain text.
    pub messages: Vec<String>,
    /// Bodies of `player_chat` messages.
    pub chats: Vec<String>,
    /// How many of them carried a signature.
    pub signed_chats: u32,
    pub packs_pushed: Vec<Uuid>,
    pub packs_popped: Vec<Option<Uuid>>,
    /// Plugin messages from the server.
    pub payloads: Vec<(String, Vec<u8>)>,
    pub commands: Option<Commands>,
    pub suggestions: Vec<CommandSuggestions>,
    /// Every recognized packet from the server, in order.
    pub kinds: Vec<(Phase, PacketKind)>,
    pub disconnect: Option<String>,
    /// Wait this long before acknowledging `start_configuration`.
    pub ack_delay: Duration,
    /// Wait this long before acknowledging `finish_configuration`.
    hold: Duration,
    /// When the held `finish_configuration` is acknowledged.
    finish_at: Option<tokio::time::Instant>,
    suggestion_id: i32,
    signer: Option<Signer>,
    /// Last absolute position from `player_position` (confirmed at once,
    /// like the vanilla client) or from our own movement.
    pub position: Option<(f64, f64, f64)>,
    pub teleports: u32,
    /// Chunks received (x, z), with the packet of each.
    pub chunks: Vec<LevelChunkWithLight>,
    pub maps: Vec<MapItemData>,
    pub slots: Vec<ContainerSetSlot>,
    pub titles: Vec<String>,
    pub bossbars: Vec<String>,
    /// Tab headers, plain text.
    pub tab_headers: Vec<String>,
    pub respawns: u32,
    /// `player_loaded` sent (769+), or the world counted as shown before.
    pub worlds_shown: u32,
    teleported: bool,
    batch_done: bool,
    showing: bool,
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

impl Player {
    pub async fn join(
        addr: SocketAddr,
        module: Arc<dyn VersionModule>,
        opts: JoinOptions,
    ) -> Result<Self, ClientError> {
        let mut c = Client::connect_via(addr, module.clone(), opts.proxy_source).await?;
        c.send(&Intention {
            protocol: module.protocol().0,
            address: opts.host.clone(),
            port: addr.port(),
            intent: Intention::LOGIN,
        })
        .await?;
        c.phase = Phase::Login;
        c.send(&LoginStart {
            name: opts.name.clone(),
            uuid: pumbo_identity::offline_uuid(&opts.name),
        })
        .await?;
        loop {
            let (kind, f) = c.recv().await?;
            match kind {
                Some(PacketKind::LoginCompression) => {
                    let p: LoginCompression = c.decode(&f)?;
                    c.set_compression(p.threshold);
                }
                Some(PacketKind::LoginFinished) => break,
                Some(PacketKind::LoginDisconnect) => {
                    let d: LoginDisconnect = c.decode(&f)?;
                    return Err(ClientError::Protocol(format!("refused: {}", d.reason_json)));
                }
                Some(PacketKind::Hello) => {
                    let _: EncryptionRequest = c.decode(&f)?;
                    return Err(ClientError::Protocol(
                        "online login not supported here".into(),
                    ));
                }
                _ => {}
            }
        }
        c.send(&LoginAcknowledged).await?;
        c.phase = Phase::Configuration;
        c.send(&client_information()).await?;
        let mut brand = Vec::new();
        brand.put_string(&opts.brand, 32_767)?;
        c.send(&ServerboundCustomPayload {
            channel: "minecraft:brand".into(),
            data: brand,
        })
        .await?;
        let mut p = Self {
            c,
            opts,
            logins: Vec::new(),
            reconfigurations: 0,
            messages: Vec::new(),
            chats: Vec::new(),
            signed_chats: 0,
            packs_pushed: Vec::new(),
            packs_popped: Vec::new(),
            payloads: Vec::new(),
            commands: None,
            suggestions: Vec::new(),
            kinds: Vec::new(),
            disconnect: None,
            ack_delay: Duration::ZERO,
            hold: Duration::ZERO,
            finish_at: None,
            suggestion_id: 0,
            signer: None,
            position: None,
            teleports: 0,
            chunks: Vec::new(),
            maps: Vec::new(),
            slots: Vec::new(),
            titles: Vec::new(),
            bossbars: Vec::new(),
            tab_headers: Vec::new(),
            respawns: 0,
            worlds_shown: 0,
            teleported: false,
            batch_done: false,
            showing: false,
        };
        let joined = p
            .pump(Duration::from_secs(30), |p| !p.logins.is_empty())
            .await?;
        if !joined {
            return Err(ClientError::Protocol(format!(
                "no play login: {:?}",
                p.disconnect
            )));
        }
        Ok(p)
    }

    /// Reads for up to `wait`, handling everything, until `until` holds or
    /// the server disconnects; returns whether `until` holds.
    pub async fn pump(
        &mut self,
        wait: Duration,
        mut until: impl FnMut(&Self) -> bool,
    ) -> Result<bool, ClientError> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if until(self) {
                return Ok(true);
            }
            if self.disconnect.is_some() {
                return Ok(false);
            }
            let now = tokio::time::Instant::now();
            if self.finish_at.is_some_and(|at| at <= now) {
                self.finish_at = None;
                self.finish_configuration().await?;
                continue;
            }
            let left = deadline.saturating_duration_since(now);
            if left.is_zero() {
                return Ok(false);
            }
            let wait = self
                .finish_at
                .map_or(left, |at| left.min(at.saturating_duration_since(now)));
            let (kind, f) = match self.c.recv_within(wait).await {
                Ok(x) => x,
                Err(ClientError::Timeout) if self.finish_at.is_some() => continue,
                Err(ClientError::Timeout) => return Ok(until(self)),
                Err(ClientError::Closed) => {
                    self.disconnect = Some("connection closed".into());
                    return Ok(until(self));
                }
                Err(e) => return Err(e),
            };
            match self.handle(kind, &f).await {
                // The server closed after its last packets (a kick): the reply to one
                // of them fails, the packets already received (the disconnect) are
                // still read.
                Err(ClientError::Io(e)) if closed_by_server(&e) => {}
                r => r?,
            }
        }
    }

    async fn handle(&mut self, kind: Option<PacketKind>, f: &RawFrame) -> Result<(), ClientError> {
        let phase = self.c.phase;
        if let Some(k) = kind {
            self.kinds.push((phase, k));
        }
        match kind {
            Some(PacketKind::KeepAlive) => {
                let k: KeepAlive = self.c.decode(f)?;
                self.c.send(&k).await?;
                self.c.keep_alives += 1;
            }
            Some(PacketKind::Ping) => {
                let p: Ping = self.c.decode(f)?;
                self.c.send(&Pong { id: p.id }).await?;
            }
            Some(PacketKind::Disconnect) => {
                let d: Disconnect = self.c.decode(f)?;
                self.disconnect = Some(
                    pumbo_text::Component::from_nbt(&d.reason)
                        .map(|c| c.plain_text())
                        .unwrap_or_else(|_| format!("{:?}", d.reason)),
                );
            }
            Some(PacketKind::CustomPayload) => {
                let p: ClientboundCustomPayload = self.c.decode(f)?;
                self.payloads.push((p.channel, p.data));
            }
            Some(PacketKind::ResourcePackPush) => {
                let p: ResourcePackPush = self.c.decode(f)?;
                self.packs_pushed.push(p.id);
                for result in [
                    ResourcePackResponse::ACCEPTED,
                    ResourcePackResponse::DOWNLOADED,
                    ResourcePackResponse::SUCCESSFULLY_LOADED,
                ] {
                    self.c
                        .send(&ResourcePackResponse { id: p.id, result })
                        .await?;
                }
            }
            Some(PacketKind::ResourcePackPop) => {
                let p: ResourcePackPop = self.c.decode(f)?;
                self.packs_popped.push(p.id);
            }
            Some(PacketKind::CookieRequest) => {
                let q: CookieRequest = self.c.decode(f)?;
                self.c
                    .send(&CookieResponse {
                        key: q.key,
                        payload: None,
                    })
                    .await?;
            }
            _ => {}
        }
        match (phase, kind) {
            (Phase::Configuration, Some(PacketKind::SelectKnownPacks)) => {
                let offered: SelectKnownPacks = self.c.decode(f)?;
                let reply = if self.opts.known_packs {
                    offered
                } else {
                    SelectKnownPacks { packs: Vec::new() }
                };
                self.c.send(&reply).await?;
            }
            (Phase::Configuration, Some(PacketKind::CodeOfConduct)) => {
                self.c.send(&AcceptCodeOfConduct).await?;
            }
            (Phase::Configuration, Some(PacketKind::FinishConfiguration)) => {
                if self.hold.is_zero() {
                    self.finish_configuration().await?;
                } else {
                    self.finish_at = Some(tokio::time::Instant::now() + self.hold);
                }
            }
            (Phase::Play, Some(PacketKind::StartConfiguration)) => {
                tokio::time::sleep(self.ack_delay).await;
                self.c.send(&ConfigurationAcknowledged).await?;
                self.c.phase = Phase::Configuration;
                self.reconfigurations += 1;
            }
            (Phase::Play, Some(PacketKind::Login)) => {
                let login: Login = self.c.decode(f)?;
                self.logins.push(login);
                self.new_level();
            }
            (Phase::Play, Some(PacketKind::Respawn)) => {
                let _: Respawn = self.c.decode(f)?;
                self.respawns += 1;
                self.new_level();
            }
            (Phase::Play, Some(PacketKind::PlayerPosition)) => {
                let p: PlayerPosition = self.c.decode(f)?;
                self.teleports += 1;
                self.c
                    .send(&AcceptTeleportation {
                        id: p.teleport_id,
                        at: Some((p.x, p.y, p.z, p.yaw, p.pitch)),
                    })
                    .await?;
                if p.flags == 0 {
                    self.position = Some((p.x, p.y, p.z));
                    self.c
                        .send(&MovePlayerPosRot(MovePlayer {
                            position: Some((p.x, p.y, p.z)),
                            rotation: Some((p.yaw, p.pitch)),
                            flags: 0,
                        }))
                        .await?;
                    // One position per client tick (26.3 vanilla kicks a second one).
                    self.tick_end().await?;
                }
                self.teleported = true;
                self.maybe_shown().await?;
            }
            (Phase::Play, Some(PacketKind::LevelChunkWithLight)) => {
                self.chunks.push(self.c.decode(f)?);
            }
            (Phase::Play, Some(PacketKind::ChunkBatchFinished)) => {
                let _: ChunkBatchFinished = self.c.decode(f)?;
                self.c
                    .send(&ChunkBatchReceived {
                        chunks_per_tick: 9.0,
                    })
                    .await?;
                self.batch_done = true;
                self.maybe_shown().await?;
            }
            (Phase::Play, Some(PacketKind::MapItemData)) => {
                self.maps.push(self.c.decode(f)?);
            }
            (Phase::Play, Some(PacketKind::ContainerSetSlot)) => {
                self.slots.push(self.c.decode(f)?);
            }
            (Phase::Play, Some(PacketKind::SetTitleText)) => {
                let t: SetTitleText = self.c.decode(f)?;
                if let Ok(c) = pumbo_text::Component::from_nbt(&t.text) {
                    self.titles.push(c.plain_text());
                }
            }
            (Phase::Play, Some(PacketKind::TabList)) => {
                let t: TabList = self.c.decode(f)?;
                if let Ok(c) = pumbo_text::Component::from_nbt(&t.header) {
                    self.tab_headers.push(c.plain_text());
                }
            }
            (Phase::Play, Some(PacketKind::BossEvent)) => {
                let b: BossEvent = self.c.decode(f)?;
                if let BossAction::Add { title, .. } = b.action
                    && let Ok(c) = pumbo_text::Component::from_nbt(&title)
                {
                    self.bossbars.push(c.plain_text());
                }
            }
            (Phase::Play, Some(PacketKind::SystemChat)) => {
                let m: SystemChat = self.c.decode(f)?;
                if let Ok(c) = pumbo_text::Component::from_nbt(&m.content) {
                    self.messages.push(c.plain_text());
                }
            }
            (Phase::Play, Some(PacketKind::Commands)) => {
                self.commands = Some(self.c.decode(f)?);
            }
            (Phase::Play, Some(PacketKind::CommandSuggestions)) => {
                self.suggestions.push(self.c.decode(f)?);
            }
            (Phase::Play, None) if Some(f.id) == self.opts.player_chat_id => {
                self.player_chat(&f.payload)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// `client_tick_end` (768+): closes a client tick.
    pub async fn tick_end(&mut self) -> Result<(), ClientError> {
        let has = self
            .c
            .module()
            .packet_id(
                Phase::Play,
                Direction::Serverbound,
                PacketKind::ClientTickEnd,
            )
            .is_some();
        if has {
            self.c.send(&ClientTickEnd).await?;
        }
        Ok(())
    }

    /// The current level shows (position and chunks there).
    pub fn shown(&self) -> bool {
        !self.showing
    }

    fn new_level(&mut self) {
        // Like the vanilla client: no movement until the new position arrives.
        self.position = None;
        self.showing = true;
        self.teleported = false;
        self.batch_done = false;
    }

    /// Like the vanilla client: once the chunks and the position are there,
    /// the loading screen closes (`player_loaded` from 769).
    async fn maybe_shown(&mut self) -> Result<(), ClientError> {
        if !(self.showing && self.teleported && self.batch_done) {
            return Ok(());
        }
        self.showing = false;
        self.worlds_shown += 1;
        let has = self
            .c
            .module()
            .packet_id(
                Phase::Play,
                Direction::Serverbound,
                PacketKind::PlayerLoaded,
            )
            .is_some();
        if has {
            self.c.send(&PlayerLoaded).await?;
        }
        Ok(())
    }

    /// Falls from the current position like the vanilla client (gravity
    /// 0.08 and drag 0.98 per tick, applied after the move), one movement
    /// packet per 50 ms tick, until `ground` or `ticks`. Handles everything
    /// that arrives meanwhile. Returns the heights reported.
    pub async fn fall(&mut self, ground: f64, ticks: u32) -> Result<Vec<f64>, ClientError> {
        let (x, mut y, z) = self
            .position
            .ok_or(ClientError::Protocol("no position".into()))?;
        let tick_end = self
            .c
            .module()
            .packet_id(
                Phase::Play,
                Direction::Serverbound,
                PacketKind::ClientTickEnd,
            )
            .is_some();
        let mut v: f64 = 0.0;
        let mut reported = Vec::new();
        for _ in 0..ticks {
            if v.abs() < 0.003 {
                v = 0.0;
            }
            y += v;
            v = (v - 0.08) * f64::from(0.98f32);
            let landed = y <= ground;
            if landed {
                y = ground;
            }
            self.c
                .send(&MovePlayerPos(MovePlayer {
                    position: Some((x, y, z)),
                    rotation: None,
                    flags: if landed { MOVE_ON_GROUND } else { 0 },
                }))
                .await?;
            if tick_end {
                self.c.send(&ClientTickEnd).await?;
            }
            reported.push(y);
            self.position = Some((x, y, z));
            self.pump(Duration::from_millis(50), |_| false).await?;
            if landed || self.disconnect.is_some() {
                break;
            }
        }
        Ok(reported)
    }

    pub fn module(&self) -> &Arc<dyn VersionModule> {
        self.c.module()
    }

    async fn finish_configuration(&mut self) -> Result<(), ClientError> {
        self.c.send(&FinishConfiguration).await?;
        self.c.phase = Phase::Play;
        Ok(())
    }

    /// From now on, acknowledges the end of each configuration phase only
    /// after `duration`, still answering keep-alives meanwhile.
    pub fn hold_configuration(&mut self, duration: Duration) {
        self.hold = duration;
    }

    /// Chat and commands exist only in play: in a configuration phase (a
    /// server switch) this first handles packets until play, for up to the
    /// client timeout.
    async fn until_play(&mut self) -> Result<(), ClientError> {
        let wait = self.c.timeout;
        if self.c.phase == Phase::Play || self.pump(wait, |p| p.c.phase == Phase::Play).await? {
            return Ok(());
        }
        Err(ClientError::Protocol(match &self.disconnect {
            Some(why) => format!("disconnected before play: {why}"),
            None => format!("not in play after {} s", wait.as_secs()),
        }))
    }

    pub async fn close(self) {
        let _ = self.c.close().await;
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn rand_bytes<const N: usize>() -> Result<[u8; N], ClientError> {
    let mut b = [0u8; N];
    aws_lc_rs::rand::fill(&mut b).map_err(|_| ClientError::Protocol("no randomness".into()))?;
    Ok(b)
}

/// Phase and direction helpers for tests that read `kinds`.
pub fn saw(p: &Player, phase: Phase, kind: PacketKind) -> usize {
    p.kinds
        .iter()
        .filter(|(ph, k)| *ph == phase && *k == kind)
        .count()
}

fn closed_by_server(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(e.kind(), BrokenPipe | ConnectionReset | ConnectionAborted)
}
