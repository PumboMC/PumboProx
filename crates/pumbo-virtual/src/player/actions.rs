//! What a plugin asks for during play: a map, slots, experience, time, game mode, another world.

use std::sync::Arc;

use pumbo_protocol::packets::world::{
    ClockUpdate, ContainerSetSlot, GameEvent, ItemStack, PlayerAbilities, Respawn, SetExperience,
    SetHeldSlot, SetTime, Sound, SoundRef,
};
use pumbo_protocol::{Direction, PacketKind, Phase, VersionModule};

use super::{HOTBAR_0, Hand, LEVELS, OFF_HAND, Out, Position, State, VirtualPlayer, push};
use crate::Error;
use crate::map::{MapImage, filled_map};
use crate::world::{GameMode, World};

impl VirtualPlayer {
    /// A map in hand; sent once the world is loaded.
    pub fn show_map(&mut self, image: MapImage, hand: Hand, out: &mut Out) -> Result<(), Error> {
        self.map = Some((image, hand));
        if self.loaded {
            self.send_map(out)?;
        }
        Ok(())
    }

    pub(super) fn send_map(&mut self, out: &mut Out) -> Result<(), Error> {
        let Some((image, hand)) = self.map.clone() else {
            return Ok(());
        };
        let m = &*self.module;
        let id = m
            .packet_id(Phase::Play, Direction::Clientbound, PacketKind::MapItemData)
            .ok_or(Error::NoPacket(PacketKind::MapItemData))?;
        out.push((id, image.payload.clone()));
        let slot = match hand {
            Hand::Main => HOTBAR_0,
            Hand::Off => OFF_HAND,
        };
        self.set_slot(slot, filled_map(m, image.id)?, out)?;
        if hand == Hand::Main {
            push(out, m, Phase::Play, &SetHeldSlot { slot: 0 })?;
        }
        Ok(())
    }

    fn set_slot(&self, slot: i16, item: ItemStack, out: &mut Out) -> Result<(), Error> {
        push(
            out,
            &*self.module,
            Phase::Play,
            &ContainerSetSlot {
                container: 0,
                state_id: 0,
                slot,
                item,
            },
        )
    }

    /// Empties the hotbar slot and the off hand the proxy uses.
    pub fn clear_inventory(&mut self, out: &mut Out) -> Result<(), Error> {
        self.map = None;
        if self.state != State::Play {
            return Ok(());
        }
        self.set_slot(HOTBAR_0, ItemStack::default(), out)?;
        self.set_slot(OFF_HAND, ItemStack::default(), out)
    }

    pub fn set_xp(&self, bar: f32, level: i32, out: &mut Out) -> Result<(), Error> {
        push(
            out,
            &*self.module,
            Phase::Play,
            &SetExperience {
                bar: bar.clamp(0.0, 1.0),
                level: level.max(0),
                total: 0,
            },
        )
    }

    /// Fixed time of day (the void has a fixed time; the clock does not run).
    pub fn set_time(&self, ticks: i64, out: &mut Out) -> Result<(), Error> {
        let m = &*self.module;
        let f = m.features();
        let clocks = if f.set_time_clocks {
            let n = pumbo_data::synced(m.protocol())?
                .and_then(|s| s.registry("minecraft:world_clock"))
                .map_or(0, |r| r.entries.len());
            (0..n)
                .map(|i| ClockUpdate {
                    clock: i32::try_from(i).unwrap_or(0),
                    ticks,
                    partial_tick: 0.0,
                    rate: 0.0,
                })
                .collect()
        } else {
            Vec::new()
        };
        push(
            out,
            m,
            Phase::Play,
            &SetTime {
                world_age: 0,
                // Before 768 a negative time of day stops the clock.
                time_of_day: if f.set_time_ticking_flag {
                    ticks
                } else {
                    -ticks.max(1)
                },
                ticking: false,
                clocks,
            },
        )
    }

    pub fn set_game_mode(&mut self, mode: GameMode, out: &mut Out) -> Result<(), Error> {
        self.game_mode = mode;
        push(
            out,
            &*self.module,
            Phase::Play,
            &GameEvent {
                event: GameEvent::CHANGE_GAME_MODE,
                value: mode.id() as f32,
            },
        )
    }

    /// May fly / is flying (e.g. so a player does not fall in an empty world).
    pub fn set_flying(&mut self, allow: bool, flying: bool, out: &mut Out) -> Result<(), Error> {
        self.abilities = PlayerAbilities::INVULNERABLE
            | if allow { PlayerAbilities::MAY_FLY } else { 0 }
            | if flying && allow {
                PlayerAbilities::FLYING
            } else {
                0
            };
        self.send_abilities(out)
    }

    /// Another world in the same connection: `respawn`, no reconfiguration
    /// (§5.2). The level key alternates, so the old chunks are dropped.
    pub fn change_world(
        &mut self,
        world: Arc<World>,
        at: Position,
        commands: Vec<String>,
        out: &mut Out,
    ) -> Result<(), Error> {
        self.world = world;
        self.at = at;
        self.game_mode = self.world.options.game_mode;
        // The next gate's commands (PumboFilter's /captcha, then PumboAuth's
        // /login): the client keeps the old tree until it gets a new one.
        let new_commands = self.commands != commands;
        self.commands = commands;
        if self.state != State::Play {
            return Ok(());
        }
        if new_commands {
            push(
                out,
                &*self.module.clone(),
                Phase::Play,
                &self.command_tree()?,
            )?;
        }
        self.level = (self.level + 1) % LEVELS.len();
        let dimension_type = self.prepared()?.dimension_type;
        push(
            out,
            &*self.module.clone(),
            Phase::Play,
            &Respawn {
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
                data_kept: 0,
            },
        )?;
        self.after_spawn(out, false)?;
        // The map stays in hand across worlds.
        Ok(())
    }
}

/// `sound` by name at a position, with the ID of this version when it has one.
pub fn sound(
    module: &dyn VersionModule,
    name: &str,
    at: Position,
    volume: f32,
    pitch: f32,
) -> Result<Sound, Error> {
    let tables = pumbo_data::tables(module.protocol())?;
    let sound = match tables
        .registry("minecraft:sound_event")
        .and_then(|r| r.id(name))
    {
        Some(id) => SoundRef::Id(i32::try_from(id).unwrap_or(0)),
        None => SoundRef::Named {
            name: name.into(),
            range: None,
        },
    };
    Ok(Sound {
        sound,
        // "master"
        category: 0,
        x: (at.x * 8.0) as i32,
        y: (at.y * 8.0) as i32,
        z: (at.z * 8.0) as i32,
        volume,
        pitch,
        seed: 0,
    })
}
