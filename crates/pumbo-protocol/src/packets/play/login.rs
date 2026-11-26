//! Phase markers, the death location, game modes and the play `login`.

use super::super::common::empty_packet;
use super::super::{Ctx, Packet};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Position, Reader, WriteExt};

empty_packet!(
    /// `start_configuration`: back to the configuration phase.
    StartConfiguration,
    StartConfiguration
);
empty_packet!(
    /// `configuration_acknowledged`.
    ConfigurationAcknowledged,
    ConfigurationAcknowledged
);
empty_packet!(
    /// `bundle_delimiter`: starts or ends a bundle of packets.
    BundleDelimiter,
    BundleDelimiter
);

/// Where the player died.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeathLocation {
    pub dimension: String,
    pub position: Position,
}

/// Current and previous game mode of play `login` and `respawn`: VarInts
/// from 777 (previous as ID + 1, 0 for none), a byte and a signed byte before.
pub(crate) fn read_game_modes(
    r: &mut Reader<'_>,
    f: crate::VersionFeatures,
) -> Result<(i32, Option<i32>), DecodeError> {
    Ok(if f.play_login_game_mode_varint {
        let gm = r.varint()?;
        let prev = r.varint()?;
        (gm, (prev != 0).then(|| prev.wrapping_sub(1)))
    } else {
        let gm = i32::from(r.u8()?);
        let prev = r.i8()?;
        (gm, (prev != -1).then_some(i32::from(prev)))
    })
}

pub(crate) fn put_game_modes(
    out: &mut Vec<u8>,
    f: crate::VersionFeatures,
    game_mode: i32,
    previous: Option<i32>,
) {
    if f.play_login_game_mode_varint {
        out.put_varint(game_mode);
        out.put_varint(previous.map_or(0, |g| g.wrapping_add(1)));
    } else {
        out.put_u8(game_mode as u8);
        out.put_i8(previous.map_or(-1, |g| g as i8));
    }
}

/// `login` (play).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub entity_id: i32,
    pub hardcore: bool,
    pub dimensions: Vec<String>,
    pub max_players: i32,
    pub view_distance: i32,
    pub simulation_distance: i32,
    pub reduced_debug_info: bool,
    pub respawn_screen: bool,
    pub limited_crafting: bool,
    pub dimension_type: i32,
    pub dimension: String,
    pub hashed_seed: i64,
    pub game_mode: i32,
    pub previous_game_mode: Option<i32>,
    pub debug: bool,
    pub flat: bool,
    pub death_location: Option<DeathLocation>,
    pub portal_cooldown: i32,
    /// From 768.
    pub sea_level: i32,
    /// From 776.
    pub online_mode: bool,
    pub enforces_secure_chat: bool,
}

impl Packet for Login {
    const KIND: PacketKind = PacketKind::Login;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let f = ctx.features;
        let entity_id = r.i32()?;
        let hardcore = r.bool()?;
        let n = r.count(4096, 1, "dimensions")?;
        let dimensions = (0..n).map(|_| r.identifier()).collect::<Result<_, _>>()?;
        let max_players = r.varint()?;
        let view_distance = r.varint()?;
        let simulation_distance = r.varint()?;
        let reduced_debug_info = r.bool()?;
        let respawn_screen = r.bool()?;
        let limited_crafting = r.bool()?;
        let dimension_type = r.varint()?;
        let dimension = r.identifier()?;
        let hashed_seed = r.i64()?;
        let (game_mode, previous_game_mode) = read_game_modes(r, f)?;
        let debug = r.bool()?;
        let flat = r.bool()?;
        let death_location = r.option(|r| {
            Ok(DeathLocation {
                dimension: r.identifier()?,
                position: r.position()?,
            })
        })?;
        let portal_cooldown = r.varint()?;
        let sea_level = if f.play_login_sea_level {
            r.varint()?
        } else {
            0
        };
        let online_mode = if f.play_login_online_mode {
            r.bool()?
        } else {
            false
        };
        let enforces_secure_chat = r.bool()?;
        Ok(Self {
            entity_id,
            hardcore,
            dimensions,
            max_players,
            view_distance,
            simulation_distance,
            reduced_debug_info,
            respawn_screen,
            limited_crafting,
            dimension_type,
            dimension,
            hashed_seed,
            game_mode,
            previous_game_mode,
            debug,
            flat,
            death_location,
            portal_cooldown,
            sea_level,
            online_mode,
            enforces_secure_chat,
        })
    }

    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        let f = ctx.features;
        out.put_i32(self.entity_id);
        out.put_bool(self.hardcore);
        out.put_len(self.dimensions.len(), 4096, "dimensions")?;
        for d in &self.dimensions {
            out.put_identifier(d)?;
        }
        out.put_varint(self.max_players);
        out.put_varint(self.view_distance);
        out.put_varint(self.simulation_distance);
        out.put_bool(self.reduced_debug_info);
        out.put_bool(self.respawn_screen);
        out.put_bool(self.limited_crafting);
        out.put_varint(self.dimension_type);
        out.put_identifier(&self.dimension)?;
        out.put_i64(self.hashed_seed);
        put_game_modes(out, f, self.game_mode, self.previous_game_mode);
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
        if f.play_login_online_mode {
            out.put_bool(self.online_mode);
        }
        out.put_bool(self.enforces_secure_chat);
        Ok(())
    }
}
