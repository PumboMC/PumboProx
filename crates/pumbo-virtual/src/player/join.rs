//! Joining the world: the packets of the play part of a join, in vanilla's order.

use pumbo_protocol::packets::commands::{
    Commands, FLAG_EXECUTABLE, NODE_ARGUMENT, NODE_LITERAL, NODE_ROOT, Node, Parser,
    ParserProperties,
};
use pumbo_protocol::packets::play::Login;
use pumbo_protocol::packets::world::{
    ChunkBatchFinished, ChunkBatchStart, GameEvent, InfoEntry, PlayerAbilities, PlayerInfoUpdate,
    SetChunkCacheCenter, SetDefaultSpawnPosition, SetHeldSlot,
};
use pumbo_protocol::{Direction, PacketKind, Phase};

use super::{ENTITY_ID, LEVELS, Out, VirtualPlayer, push};
use crate::Error;

impl VirtualPlayer {
    /// The play part of joining (or of a world change after `respawn`).
    pub(super) fn join(&mut self, out: &mut Out) -> Result<(), Error> {
        let m = self.module.clone();
        let m = &*m;
        let p = Phase::Play;
        let dimension_type = self.prepared()?.dimension_type;
        let view = i32::from(self.world.options.view_distance.clamp(2, 32));
        push(
            out,
            m,
            p,
            &Login {
                entity_id: ENTITY_ID,
                hardcore: false,
                dimensions: LEVELS.iter().map(|s| (*s).to_string()).collect(),
                max_players: 1,
                view_distance: view,
                simulation_distance: view,
                reduced_debug_info: false,
                respawn_screen: false,
                limited_crafting: false,
                dimension_type,
                dimension: self.level_name().into(),
                hashed_seed: 0,
                game_mode: self.game_mode.id(),
                previous_game_mode: None,
                debug: false,
                flat: true,
                death_location: None,
                portal_cooldown: 0,
                sea_level: 63,
                online_mode: false,
                enforces_secure_chat: false,
            },
        )?;
        self.after_spawn(out, true)
    }

    pub(super) fn level_name(&self) -> &'static str {
        LEVELS.get(self.level).copied().unwrap_or(LEVELS[0])
    }

    /// Everything after `login`/`respawn`: abilities, commands, position,
    /// Tab entry, time, spawn point, chunks.
    pub(super) fn after_spawn(&mut self, out: &mut Out, first: bool) -> Result<(), Error> {
        let m = self.module.clone();
        let m = &*m;
        let p = Phase::Play;
        self.loaded = false;
        self.batch_acknowledged = false;
        self.first_teleport_done = false;
        self.awaiting = None;
        self.queued.clear();
        self.send_abilities(out)?;
        push(out, m, p, &SetHeldSlot { slot: 0 })?;
        if first {
            push(out, m, p, &self.command_tree()?)?;
        }
        let id = self.next_teleport;
        self.next_teleport = self.next_teleport.wrapping_add(1).max(1);
        self.send_teleport(self.at, id, out)?;
        if first {
            self.tab_entry(out)?;
        }
        self.set_time(self.world.options.time, out)?;
        push(
            out,
            m,
            p,
            &SetDefaultSpawnPosition {
                dimension: self.level_name().into(),
                position: self.at.block(),
                yaw: self.at.yaw,
                pitch: 0.0,
            },
        )?;
        push(
            out,
            m,
            p,
            &GameEvent {
                event: GameEvent::LEVEL_CHUNKS_LOAD_START,
                value: 0.0,
            },
        )?;
        let (cx, cz) = self.at.chunk();
        push(out, m, p, &SetChunkCacheCenter { x: cx, z: cz })?;
        self.send_chunks(out)
    }

    fn send_chunks(&mut self, out: &mut Out) -> Result<(), Error> {
        let m = self.module.clone();
        let m = &*m;
        let biome = self.prepared()?.biome;
        let id = m
            .packet_id(
                Phase::Play,
                Direction::Clientbound,
                PacketKind::LevelChunkWithLight,
            )
            .ok_or(Error::NoPacket(PacketKind::LevelChunkWithLight))?;
        let r = i32::from(self.world.options.view_distance.clamp(1, 32));
        let (cx, cz) = self.at.chunk();
        push(out, m, Phase::Play, &ChunkBatchStart)?;
        let mut n = 0;
        for x in cx - r..=cx + r {
            for z in cz - r..=cz + r {
                out.push((id, self.world.chunk(m, biome, x, z)?));
                n += 1;
            }
        }
        push(out, m, Phase::Play, &ChunkBatchFinished { size: n })
    }

    pub(super) fn command_tree(&self) -> Result<Commands, Error> {
        let m = &*self.module;
        let string = (0..1024).find(|i| m.command_argument_type(*i) == Some("brigadier:string"));
        let mut nodes = vec![Node {
            flags: NODE_ROOT,
            children: Vec::new(),
            redirect: None,
            name: None,
            parser: None,
            suggestions: None,
        }];
        for name in &self.commands {
            let at = i32::try_from(nodes.len()).map_err(|_| Error::NoData("command tree"))?;
            let mut children = Vec::new();
            if string.is_some() {
                children.push(at + 1);
            }
            nodes.push(Node {
                flags: NODE_LITERAL | FLAG_EXECUTABLE,
                children,
                redirect: None,
                name: Some(name.clone()),
                parser: None,
                suggestions: None,
            });
            if let Some(id) = string {
                nodes.push(Node {
                    flags: NODE_ARGUMENT | FLAG_EXECUTABLE,
                    children: Vec::new(),
                    redirect: None,
                    name: Some("args".into()),
                    parser: Some(Parser {
                        id,
                        // Greedy phrase.
                        properties: ParserProperties::String(2),
                    }),
                    suggestions: None,
                });
            }
            if let Some(root) = nodes.first_mut() {
                root.children.push(at);
            }
        }
        Ok(Commands { nodes, root: 0 })
    }

    /// The player's own Tab entry with its profile properties, so the skin
    /// shows in third person (PumboSkins sets `textures` before this).
    fn tab_entry(&self, out: &mut Out) -> Result<(), Error> {
        push(
            out,
            &*self.module,
            Phase::Play,
            &PlayerInfoUpdate {
                actions: PlayerInfoUpdate::ADD
                    | PlayerInfoUpdate::GAME_MODE
                    | PlayerInfoUpdate::LISTED
                    | PlayerInfoUpdate::LATENCY
                    | PlayerInfoUpdate::LIST_ORDER
                    | PlayerInfoUpdate::HAT,
                entries: vec![InfoEntry {
                    id: self.profile.id,
                    profile: Some(self.profile.clone()),
                    game_mode: self.game_mode.id(),
                    listed: true,
                    show_hat: true,
                    ..InfoEntry::default()
                }],
            },
        )
    }

    pub(super) fn send_abilities(&self, out: &mut Out) -> Result<(), Error> {
        push(
            out,
            &*self.module,
            Phase::Play,
            &PlayerAbilities {
                flags: self.abilities,
                flying_speed: 0.05,
                fov_modifier: 0.1,
            },
        )
    }
}
