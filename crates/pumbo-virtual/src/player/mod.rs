//! One player in a virtual world (plan §5.2, §5.4, §5.5).
//!
//! The session calls [`VirtualPlayer::start`] while the client is in the
//! configuration phase, passes every client frame to
//! [`VirtualPlayer::on_frame`] and sends what lands in [`Out`]. Keep-alives,
//! client settings and plugin messages stay with the session (it tracks them
//! for backends anyway).
//!
//! Joining follows vanilla's order: `login`, abilities, held slot, command
//! tree, position, the player's own Tab entry (with the skin), time, spawn
//! point, "wait for chunks", chunk centre, one chunk batch. The world counts
//! as loaded on `player_loaded` (769+) or on the confirmed first teleport and
//! the acknowledged chunk batch (767, 768); a map is shown only then, since
//! the client draws none before its chunks (spec §2.4).

use std::collections::VecDeque;
use std::sync::Arc;

use bytes::Bytes;
use pumbo_protocol::packets::common::{ClientboundCustomPayload, GameProfile};
use pumbo_protocol::packets::configuration::{FinishConfiguration, SelectKnownPacks};
use pumbo_protocol::packets::play::{Chat, ChatCommand, ChatCommandSigned};
use pumbo_protocol::packets::world::{
    AcceptTeleportation, MovePlayer, PlayerAbilities, PlayerPosition,
};
use pumbo_protocol::packets::{self, Ctx, Packet};
use pumbo_protocol::types::{Position as BlockPosition, WriteExt};
use pumbo_protocol::{Direction, PacketKind, Phase, VersionModule};

use crate::Error;
use crate::map::MapImage;
use crate::registry::{self, Prepared};
use crate::world::{GameMode, World};

mod actions;
mod join;

pub use actions::sound;

/// Frames for the client: (packet ID, payload).
pub type Out = Vec<(i32, Bytes)>;

/// Entity ID of the player in the virtual world (nobody else is there).
const ENTITY_ID: i32 = 1;
/// Hotbar slot 0 in the player's inventory window; 45 is the off hand.
const HOTBAR_0: i16 = 36;
const OFF_HAND: i16 = 45;
/// Two level keys: a world change switches between them, so the client builds
/// a new level instead of keeping the old chunks.
const LEVELS: [&str; 2] = ["pumbo:virtual", "pumbo:virtual_b"];

/// A position with rotation.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

impl Position {
    pub fn at(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
            ..Self::default()
        }
    }

    fn chunk(&self) -> (i32, i32) {
        ((self.x.floor() as i32) >> 4, (self.z.floor() as i32) >> 4)
    }

    fn block(&self) -> BlockPosition {
        BlockPosition {
            x: self.x.floor() as i32,
            y: self.y.floor() as i32,
            z: self.z.floor() as i32,
        }
    }
}

/// What the player did, for whoever drives the world (WIT `virtual.input`).
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// A position report after the last teleport was confirmed.
    Moved {
        position: Position,
        on_ground: bool,
    },
    TeleportConfirmed(i32),
    /// The client shows the world (chunks there, first teleport confirmed).
    Loaded,
    Chat(String),
    /// A command line without the slash. Never logged by the host (it may be
    /// `/login <password>`).
    Command(String),
    Settings,
    Brand(String),
    PluginMessage(String, Vec<u8>),
    KeepaliveRtt(u32),
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hand {
    Main,
    Off,
}

/// Result of a client frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    /// Taken (or ignored on purpose).
    Done,
    /// The client acknowledged the end of configuration and joined the world.
    Joined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Known packs offered, waiting for the answer.
    Packs,
    /// Registries and `finish_configuration` sent.
    Finishing,
    Play,
}

/// One player in a virtual world.
#[derive(Debug)]
pub struct VirtualPlayer {
    module: Arc<dyn VersionModule>,
    profile: GameProfile,
    world: Arc<World>,
    at: Position,
    /// Command names in the tree (literal + greedy text).
    commands: Vec<String>,
    state: State,
    prepared: Option<Arc<Prepared>>,
    level: usize,
    next_teleport: i32,
    awaiting: Option<(i32, Position)>,
    queued: VecDeque<(Position, i32)>,
    batch_acknowledged: bool,
    first_teleport_done: bool,
    loaded: bool,
    map: Option<(MapImage, Hand)>,
    game_mode: GameMode,
    abilities: u8,
}

fn push<P: Packet>(out: &mut Out, m: &dyn VersionModule, phase: Phase, p: &P) -> Result<(), Error> {
    let id = m
        .packet_id(phase, Direction::Clientbound, P::KIND)
        .ok_or(Error::NoPacket(P::KIND))?;
    let payload = packets::encode(p, &Ctx::new(m, Direction::Clientbound))?;
    out.push((id, Bytes::from(payload)));
    Ok(())
}

impl VirtualPlayer {
    pub fn new(
        module: Arc<dyn VersionModule>,
        profile: GameProfile,
        world: Arc<World>,
        at: Position,
        commands: Vec<String>,
    ) -> Self {
        let game_mode = world.options.game_mode;
        Self {
            module,
            profile,
            world,
            at,
            commands,
            state: State::Packs,
            prepared: None,
            level: 0,
            next_teleport: 1,
            awaiting: None,
            queued: VecDeque::new(),
            batch_acknowledged: false,
            first_teleport_done: false,
            loaded: false,
            map: None,
            game_mode,
            abilities: PlayerAbilities::INVULNERABLE,
        }
    }

    pub fn module(&self) -> &Arc<dyn VersionModule> {
        &self.module
    }

    pub fn in_play(&self) -> bool {
        self.state == State::Play
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Our `finish_configuration` went out: the stream to the client is play.
    pub fn finishing(&self) -> bool {
        self.state != State::Packs
    }

    /// Last known position (teleport target or reported movement).
    pub fn position(&self) -> Position {
        self.at
    }

    /// The client is in configuration: brand, enabled features, known packs.
    pub fn start(&mut self, out: &mut Out) -> Result<(), Error> {
        let m = &*self.module.clone();
        let cfg = Phase::Configuration;
        let mut brand = Vec::new();
        brand.put_string("PumboProx", 32_767)?;
        push(
            out,
            m,
            cfg,
            &ClientboundCustomPayload {
                channel: "minecraft:brand".into(),
                data: brand,
            },
        )?;
        push(out, m, cfg, &registry::features(m)?)?;
        push(out, m, cfg, &registry::known_packs_offer(m))?;
        self.state = State::Packs;
        Ok(())
    }

    /// A frame from the client. Movement, teleport confirmations, chunk
    /// batches, `player_loaded`, chat and commands become inputs; the rest is
    /// ignored.
    pub fn on_frame(
        &mut self,
        phase: Phase,
        kind: Option<PacketKind>,
        payload: &[u8],
        out: &mut Out,
        inputs: &mut Vec<Input>,
    ) -> Result<Handled, Error> {
        let m = self.module.clone();
        let ctx = Ctx::new(&*m, Direction::Serverbound);
        let Some(kind) = kind else {
            return Ok(Handled::Done);
        };
        match (phase, kind) {
            (Phase::Configuration, PacketKind::SelectKnownPacks) if self.state == State::Packs => {
                let reply: SelectKnownPacks = packets::decode(payload, &ctx)?;
                let prepared = registry::prepared(&*m, registry::confirmed(&*m, &reply))?;
                out.extend(prepared.frames.iter().cloned());
                push(out, &*m, Phase::Configuration, &FinishConfiguration)?;
                self.prepared = Some(prepared);
                self.state = State::Finishing;
            }
            (Phase::Configuration, PacketKind::FinishConfiguration)
                if self.state == State::Finishing =>
            {
                self.state = State::Play;
                self.join(out)?;
                return Ok(Handled::Joined);
            }
            (Phase::Play, PacketKind::AcceptTeleportation) => {
                let t: AcceptTeleportation = packets::decode(payload, &ctx)?;
                if self.awaiting.is_some_and(|(id, _)| id == t.id) {
                    self.awaiting = None;
                    self.first_teleport_done = true;
                    inputs.push(Input::TeleportConfirmed(t.id));
                    if let Some((next, id)) = self.queued.pop_front() {
                        self.send_teleport(next, id, out)?;
                    }
                    self.check_loaded(out, inputs)?;
                }
            }
            (
                Phase::Play,
                PacketKind::MovePlayerPos
                | PacketKind::MovePlayerPosRot
                | PacketKind::MovePlayerRot
                | PacketKind::MovePlayerStatusOnly,
            ) => {
                let mv = MovePlayer::decode_kind(kind, payload)?;
                // Like vanilla: reports before the confirmation are stale.
                if self.awaiting.is_some() {
                    return Ok(Handled::Done);
                }
                if let Some((x, y, z)) = mv.position {
                    self.at.x = x;
                    self.at.y = y;
                    self.at.z = z;
                }
                if let Some((yaw, pitch)) = mv.rotation {
                    self.at.yaw = yaw;
                    self.at.pitch = pitch;
                }
                inputs.push(Input::Moved {
                    position: self.at,
                    on_ground: mv.on_ground(),
                });
            }
            (Phase::Play, PacketKind::ChunkBatchReceived) => {
                self.batch_acknowledged = true;
                self.check_loaded(out, inputs)?;
            }
            (Phase::Play, PacketKind::PlayerLoaded) => {
                if !self.loaded {
                    self.loaded = true;
                    inputs.push(Input::Loaded);
                    self.send_map(out)?;
                }
            }
            (Phase::Play, PacketKind::Chat) => {
                let c: Chat = packets::decode(payload, &ctx)?;
                inputs.push(Input::Chat(c.message));
            }
            (Phase::Play, PacketKind::ChatCommand) => {
                let c: ChatCommand = packets::decode(payload, &ctx)?;
                inputs.push(Input::Command(c.command));
            }
            (Phase::Play, PacketKind::ChatCommandSigned) => {
                let c: ChatCommandSigned = packets::decode(payload, &ctx)?;
                inputs.push(Input::Command(c.command));
            }
            _ => {}
        }
        Ok(Handled::Done)
    }

    /// 767 and 768 have no `player_loaded`: the world counts as shown once
    /// the chunks and the first teleport are acknowledged.
    fn check_loaded(&mut self, out: &mut Out, inputs: &mut Vec<Input>) -> Result<(), Error> {
        let has_packet = self
            .module
            .packet_id(
                Phase::Play,
                Direction::Serverbound,
                PacketKind::PlayerLoaded,
            )
            .is_some();
        if !self.loaded && !has_packet && self.batch_acknowledged && self.first_teleport_done {
            self.loaded = true;
            inputs.push(Input::Loaded);
            self.send_map(out)?;
        }
        Ok(())
    }

    fn prepared(&self) -> Result<&Prepared, Error> {
        self.prepared.as_deref().ok_or(Error::NotJoined)
    }

    fn send_teleport(&mut self, at: Position, id: i32, out: &mut Out) -> Result<(), Error> {
        self.awaiting = Some((id, at));
        self.at = at;
        push(
            out,
            &*self.module,
            Phase::Play,
            &PlayerPosition {
                teleport_id: id,
                x: at.x,
                y: at.y,
                z: at.z,
                // Absolute and still: no drift after the teleport (spec §2.3, #80).
                velocity: (0.0, 0.0, 0.0),
                yaw: at.yaw,
                pitch: at.pitch,
                flags: 0,
            },
        )
    }

    /// Teleports the player; one teleport is pending at a time, the next ones
    /// wait (§5.4). `id` is what the confirmation carries (picked here when
    /// `None`); returns it, or `None` before the player is in the world.
    pub fn teleport(
        &mut self,
        at: Position,
        id: Option<i32>,
        out: &mut Out,
    ) -> Result<Option<i32>, Error> {
        if self.state != State::Play {
            self.at = at;
            return Ok(None);
        }
        let id = id.unwrap_or_else(|| {
            let id = self.next_teleport;
            self.next_teleport = self.next_teleport.wrapping_add(1).max(1);
            id
        });
        if self.awaiting.is_some() {
            self.queued.push_back((at, id));
            return Ok(Some(id));
        }
        self.send_teleport(at, id, out)?;
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldOptions;
    use pumbo_protocol::packets::world::{AcceptTeleportation, ChunkBatchReceived};
    use uuid::Uuid;

    fn frame<P: Packet>(m: &dyn VersionModule, p: &P) -> Vec<u8> {
        packets::encode(p, &Ctx::new(m, Direction::Serverbound)).unwrap()
    }

    #[test]
    fn join_teleport_load_map() {
        for v in pumbo_data::protocols() {
            let m: Arc<dyn VersionModule> =
                Arc::new(pumbo_data::DataVersion::new(pumbo_data::tables(v).unwrap()));
            let world = Arc::new(World::new(WorldOptions::default()));
            world
                .fill_layer((-2, -2), (2, 2), 64, "minecraft:smooth_stone")
                .unwrap();
            let profile = GameProfile {
                id: Uuid::from_u128(1),
                name: "Pumbo".into(),
                properties: Vec::new(),
            };
            let mut p = VirtualPlayer::new(
                m.clone(),
                profile,
                world,
                Position::at(0.5, 80.0, 0.5),
                vec!["gate".into()],
            );
            let (mut out, mut inputs) = (Vec::new(), Vec::new());
            p.start(&mut out).unwrap();
            let offer = registry::known_packs_offer(&*m);
            let cfg = Phase::Configuration;
            p.on_frame(
                cfg,
                Some(PacketKind::SelectKnownPacks),
                &frame(&*m, &offer),
                &mut out,
                &mut inputs,
            )
            .unwrap();
            let r = p
                .on_frame(
                    cfg,
                    Some(PacketKind::FinishConfiguration),
                    &[],
                    &mut out,
                    &mut inputs,
                )
                .unwrap();
            assert_eq!(r, Handled::Joined);
            p.show_map(MapImage::new(&[34; 16384]).unwrap(), Hand::Main, &mut out)
                .unwrap();
            let before = out.len();
            let pl = Phase::Play;
            p.on_frame(
                pl,
                Some(PacketKind::AcceptTeleportation),
                &frame(&*m, &AcceptTeleportation { id: 1, at: None }),
                &mut out,
                &mut inputs,
            )
            .unwrap();
            p.on_frame(
                pl,
                Some(PacketKind::ChunkBatchReceived),
                &frame(
                    &*m,
                    &ChunkBatchReceived {
                        chunks_per_tick: 9.0,
                    },
                ),
                &mut out,
                &mut inputs,
            )
            .unwrap();
            if v.0 >= 769 {
                assert!(!p.loaded());
                p.on_frame(
                    pl,
                    Some(PacketKind::PlayerLoaded),
                    &[],
                    &mut out,
                    &mut inputs,
                )
                .unwrap();
            }
            assert!(p.loaded(), "{v}");
            assert_eq!(inputs, vec![Input::TeleportConfirmed(1), Input::Loaded]);
            // Map data, the item and the held slot.
            assert_eq!(out.len() - before, 3, "{v}");
            // Another gate's world with other commands sends their tree.
            let tree = m
                .packet_id(Phase::Play, Direction::Clientbound, PacketKind::Commands)
                .unwrap();
            let next = Arc::new(World::new(WorldOptions::default()));
            let count = |out: &Out| out.iter().filter(|(id, _)| *id == tree).count();
            let mut out = Vec::new();
            p.change_world(
                next.clone(),
                Position::at(0.5, 80.0, 0.5),
                vec!["login".into()],
                &mut out,
            )
            .unwrap();
            assert_eq!(count(&out), 1, "{v}");
            let (_, body) = out.iter().find(|(id, _)| *id == tree).unwrap();
            assert!(body.windows(5).any(|w| w == b"login"), "{v}");
            let mut out = Vec::new();
            p.change_world(
                next,
                Position::at(0.5, 80.0, 0.5),
                vec!["login".into()],
                &mut out,
            )
            .unwrap();
            assert_eq!(count(&out), 0, "{v}");
        }
    }
}
