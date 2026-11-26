//! The player's state in the world: abilities, spawn, position, time, experience, respawn.

use super::super::{Ctx, Packet};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Position, Reader, WriteExt};

/// `player_abilities` (clientbound).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerAbilities {
    /// 0x01 invulnerable, 0x02 flying, 0x04 may fly, 0x08 instant break.
    pub flags: u8,
    pub flying_speed: f32,
    pub fov_modifier: f32,
}

impl PlayerAbilities {
    pub const INVULNERABLE: u8 = 0x01;
    pub const FLYING: u8 = 0x02;
    pub const MAY_FLY: u8 = 0x04;
}

impl Packet for PlayerAbilities {
    const KIND: PacketKind = PacketKind::PlayerAbilities;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            flags: r.u8()?,
            flying_speed: r.f32()?,
            fov_modifier: r.f32()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_u8(self.flags);
        out.put_f32(self.flying_speed);
        out.put_f32(self.fov_modifier);
        Ok(())
    }
}

/// `set_default_spawn_position`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetDefaultSpawnPosition {
    /// From 773.
    pub dimension: String,
    pub position: Position,
    pub yaw: f32,
    /// From 773.
    pub pitch: f32,
}

impl Packet for SetDefaultSpawnPosition {
    const KIND: PacketKind = PacketKind::SetDefaultSpawnPosition;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        if ctx.features.spawn_position_dimension {
            Ok(Self {
                dimension: r.identifier()?,
                position: r.position()?,
                yaw: r.f32()?,
                pitch: r.f32()?,
            })
        } else {
            Ok(Self {
                dimension: String::new(),
                position: r.position()?,
                yaw: r.f32()?,
                pitch: 0.0,
            })
        }
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        if ctx.features.spawn_position_dimension {
            out.put_identifier(&self.dimension)?;
        }
        out.put_position(self.position);
        out.put_f32(self.yaw);
        if ctx.features.spawn_position_dimension {
            out.put_f32(self.pitch);
        }
        Ok(())
    }
}

/// `game_event`.
#[derive(Debug, Clone, PartialEq)]
pub struct GameEvent {
    pub event: u8,
    pub value: f32,
}

impl GameEvent {
    pub const CHANGE_GAME_MODE: u8 = 3;
    /// "Start waiting for level chunks" (the loading screen waits for the
    /// player's chunk).
    pub const LEVEL_CHUNKS_LOAD_START: u8 = 13;
}

impl Packet for GameEvent {
    const KIND: PacketKind = PacketKind::GameEvent;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            event: r.u8()?,
            value: r.f32()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_u8(self.event);
        out.put_f32(self.value);
        Ok(())
    }
}

/// `player_position`: a teleport the client must confirm.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerPosition {
    pub teleport_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// From 768; before, absolute coordinates reset the velocity.
    pub velocity: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    /// Relative flags (a byte before 768).
    pub flags: i32,
}

impl Packet for PlayerPosition {
    const KIND: PacketKind = PacketKind::PlayerPosition;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        if ctx.features.player_position_velocity {
            Ok(Self {
                teleport_id: r.varint()?,
                x: r.f64()?,
                y: r.f64()?,
                z: r.f64()?,
                velocity: (r.f64()?, r.f64()?, r.f64()?),
                yaw: r.f32()?,
                pitch: r.f32()?,
                flags: r.i32()?,
            })
        } else {
            let (x, y, z) = (r.f64()?, r.f64()?, r.f64()?);
            let (yaw, pitch) = (r.f32()?, r.f32()?);
            let flags = i32::from(r.u8()?);
            Ok(Self {
                teleport_id: r.varint()?,
                x,
                y,
                z,
                velocity: (0.0, 0.0, 0.0),
                yaw,
                pitch,
                flags,
            })
        }
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        if ctx.features.player_position_velocity {
            out.put_varint(self.teleport_id);
        }
        out.put_f64(self.x);
        out.put_f64(self.y);
        out.put_f64(self.z);
        if ctx.features.player_position_velocity {
            out.put_f64(self.velocity.0);
            out.put_f64(self.velocity.1);
            out.put_f64(self.velocity.2);
        }
        out.put_f32(self.yaw);
        out.put_f32(self.pitch);
        if ctx.features.player_position_velocity {
            out.put_i32(self.flags);
        } else {
            out.put_u8(self.flags as u8);
            out.put_varint(self.teleport_id);
        }
        Ok(())
    }
}

/// One world clock in `set_time` (775+).
#[derive(Debug, Clone, PartialEq)]
pub struct ClockUpdate {
    /// ID in `minecraft:world_clock`.
    pub clock: i32,
    pub ticks: i64,
    pub partial_tick: f32,
    pub rate: f32,
}

/// `set_time`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetTime {
    pub world_age: i64,
    /// Before 775.
    pub time_of_day: i64,
    /// 768 to 774: the time of day advances.
    pub ticking: bool,
    /// From 775.
    pub clocks: Vec<ClockUpdate>,
}

impl Packet for SetTime {
    const KIND: PacketKind = PacketKind::SetTime;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let f = ctx.features;
        let world_age = r.i64()?;
        if f.set_time_clocks {
            let n = r.count(256, 7, "clocks")?;
            let clocks = (0..n)
                .map(|_| {
                    Ok(ClockUpdate {
                        clock: r.varint()?,
                        ticks: r.varlong()?,
                        partial_tick: r.f32()?,
                        rate: r.f32()?,
                    })
                })
                .collect::<Result<_, DecodeError>>()?;
            return Ok(Self {
                world_age,
                time_of_day: 0,
                ticking: false,
                clocks,
            });
        }
        let time_of_day = r.i64()?;
        let ticking = if f.set_time_ticking_flag {
            r.bool()?
        } else {
            false
        };
        Ok(Self {
            world_age,
            time_of_day,
            ticking,
            clocks: Vec::new(),
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        let f = ctx.features;
        out.put_i64(self.world_age);
        if f.set_time_clocks {
            out.put_len(self.clocks.len(), 256, "clocks")?;
            for c in &self.clocks {
                out.put_varint(c.clock);
                out.put_varlong(c.ticks);
                out.put_f32(c.partial_tick);
                out.put_f32(c.rate);
            }
            return Ok(());
        }
        out.put_i64(self.time_of_day);
        if f.set_time_ticking_flag {
            out.put_bool(self.ticking);
        }
        Ok(())
    }
}

/// `set_experience`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetExperience {
    pub bar: f32,
    pub level: i32,
    pub total: i32,
}

impl Packet for SetExperience {
    const KIND: PacketKind = PacketKind::SetExperience;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            bar: r.f32()?,
            level: r.varint()?,
            total: r.varint()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_f32(self.bar);
        out.put_varint(self.level);
        out.put_varint(self.total);
        Ok(())
    }
}

/// A sound by registry ID or by name.
#[derive(Debug, Clone, PartialEq)]
pub enum SoundRef {
    Id(i32),
    Named { name: String, range: Option<f32> },
}

/// `sound` at a position (coordinates × 8).
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub sound: SoundRef,
    pub category: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub volume: f32,
    pub pitch: f32,
    pub seed: i64,
}

impl Packet for Sound {
    const KIND: PacketKind = PacketKind::Sound;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        let id = r.varint()?;
        let sound = if id == 0 {
            SoundRef::Named {
                name: r.identifier()?,
                range: r.option(|r| r.f32())?,
            }
        } else {
            SoundRef::Id(id - 1)
        };
        Ok(Self {
            sound,
            category: r.varint()?,
            x: r.i32()?,
            y: r.i32()?,
            z: r.i32()?,
            volume: r.f32()?,
            pitch: r.f32()?,
            seed: r.i64()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        match &self.sound {
            SoundRef::Id(id) => out.put_varint(id.saturating_add(1)),
            SoundRef::Named { name, range } => {
                out.put_varint(0);
                out.put_identifier(name)?;
                out.put_bool(range.is_some());
                if let Some(r) = range {
                    out.put_f32(*r);
                }
            }
        }
        out.put_varint(self.category);
        out.put_i32(self.x);
        out.put_i32(self.y);
        out.put_i32(self.z);
        out.put_f32(self.volume);
        out.put_f32(self.pitch);
        out.put_i64(self.seed);
        Ok(())
    }
}

/// `respawn`: the spawn part of play `login` and the data kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Respawn {
    pub dimension_type: i32,
    pub dimension: String,
    pub hashed_seed: i64,
    pub game_mode: i32,
    pub previous_game_mode: Option<i32>,
    pub debug: bool,
    pub flat: bool,
    pub death_location: Option<super::super::play::DeathLocation>,
    pub portal_cooldown: i32,
    /// From 768.
    pub sea_level: i32,
    pub data_kept: u8,
}

impl Packet for Respawn {
    const KIND: PacketKind = PacketKind::Respawn;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let f = ctx.features;
        let dimension_type = r.varint()?;
        let dimension = r.identifier()?;
        let hashed_seed = r.i64()?;
        let (game_mode, previous_game_mode) = super::super::play::read_game_modes(r, f)?;
        Ok(Self {
            dimension_type,
            dimension,
            hashed_seed,
            game_mode,
            previous_game_mode,
            debug: r.bool()?,
            flat: r.bool()?,
            death_location: r.option(|r| {
                Ok(super::super::play::DeathLocation {
                    dimension: r.identifier()?,
                    position: r.position()?,
                })
            })?,
            portal_cooldown: r.varint()?,
            sea_level: if f.play_login_sea_level {
                r.varint()?
            } else {
                0
            },
            data_kept: r.u8()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        let f = ctx.features;
        out.put_varint(self.dimension_type);
        out.put_identifier(&self.dimension)?;
        out.put_i64(self.hashed_seed);
        super::super::play::put_game_modes(out, f, self.game_mode, self.previous_game_mode);
        out.put_bool(self.debug);
        out.put_bool(self.flat);
        out.put_bool(self.death_location.is_some());
        if let Some(d) = &self.death_location {
            out.put_identifier(&d.dimension)?;
            out.put_position(d.position);
        }
        out.put_varint(self.portal_cooldown);
        if f.play_login_sea_level {
            out.put_varint(self.sea_level);
        }
        out.put_u8(self.data_kept);
        Ok(())
    }
}
