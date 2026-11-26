//! Packets from the client: teleport confirmations, movement, loading and chunk batches.

use super::super::common::empty_packet;
use super::super::{Ctx, Packet};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Reader, WriteExt};

// ------------------------------------------------------------ serverbound

/// `accept_teleportation`; from 777 with the position and rotation the
/// client took.
#[derive(Debug, Clone, PartialEq)]
pub struct AcceptTeleportation {
    pub id: i32,
    /// x, y, z, yaw, pitch (777+).
    pub at: Option<(f64, f64, f64, f32, f32)>,
}

impl Packet for AcceptTeleportation {
    const KIND: PacketKind = PacketKind::AcceptTeleportation;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let id = r.varint()?;
        let at = if ctx.features.accept_teleport_position {
            Some((r.f64()?, r.f64()?, r.f64()?, r.f32()?, r.f32()?))
        } else {
            None
        };
        Ok(Self { id, at })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.id);
        if ctx.features.accept_teleport_position {
            let (x, y, z, yaw, pitch) = self.at.unwrap_or_default();
            out.put_f64(x);
            out.put_f64(y);
            out.put_f64(z);
            out.put_f32(yaw);
            out.put_f32(pitch);
        }
        Ok(())
    }
}

/// Movement flags: bit 0 on ground; from 768 bit 1 horizontal collision
/// (before, the same byte is the on-ground boolean).
pub const MOVE_ON_GROUND: u8 = 0x01;

/// `move_player_pos`, `move_player_pos_rot`, `move_player_rot` and
/// `move_player_status_only` in one shape.
#[derive(Debug, Clone, PartialEq)]
pub struct MovePlayer {
    pub position: Option<(f64, f64, f64)>,
    pub rotation: Option<(f32, f32)>,
    pub flags: u8,
}

impl MovePlayer {
    /// The packet kind for the fields present.
    pub fn kind(&self) -> PacketKind {
        match (self.position.is_some(), self.rotation.is_some()) {
            (true, true) => PacketKind::MovePlayerPosRot,
            (true, false) => PacketKind::MovePlayerPos,
            (false, true) => PacketKind::MovePlayerRot,
            (false, false) => PacketKind::MovePlayerStatusOnly,
        }
    }

    /// Decodes a payload of one of the four kinds.
    pub fn decode_kind(kind: PacketKind, payload: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new(payload);
        let position = match kind {
            PacketKind::MovePlayerPos | PacketKind::MovePlayerPosRot => {
                Some((r.f64()?, r.f64()?, r.f64()?))
            }
            PacketKind::MovePlayerRot | PacketKind::MovePlayerStatusOnly => None,
            _ => return Err(DecodeError::Invalid("not a movement packet")),
        };
        let rotation = match kind {
            PacketKind::MovePlayerPosRot | PacketKind::MovePlayerRot => Some((r.f32()?, r.f32()?)),
            _ => None,
        };
        let flags = r.u8()?;
        r.finish()?;
        Ok(Self {
            position,
            rotation,
            flags,
        })
    }

    pub fn encode_body(&self, out: &mut Vec<u8>) {
        if let Some((x, y, z)) = self.position {
            out.put_f64(x);
            out.put_f64(y);
            out.put_f64(z);
        }
        if let Some((yaw, pitch)) = self.rotation {
            out.put_f32(yaw);
            out.put_f32(pitch);
        }
        out.put_u8(self.flags);
    }

    pub fn on_ground(&self) -> bool {
        self.flags & MOVE_ON_GROUND != 0
    }
}

macro_rules! move_packet {
    ($name:ident, $kind:ident) => {
        /// One movement packet kind; see [`MovePlayer`].
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name(pub MovePlayer);

        impl Packet for $name {
            const KIND: PacketKind = PacketKind::$kind;
            fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
                let m = MovePlayer::decode_kind(Self::KIND, r.rest())?;
                Ok(Self(m))
            }
            fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
                if self.0.kind() != Self::KIND {
                    return Err(EncodeError::Invalid("movement fields for another kind"));
                }
                self.0.encode_body(out);
                Ok(())
            }
        }
    };
}

move_packet!(MovePlayerPos, MovePlayerPos);
move_packet!(MovePlayerPosRot, MovePlayerPosRot);
move_packet!(MovePlayerRot, MovePlayerRot);
move_packet!(MovePlayerStatusOnly, MovePlayerStatusOnly);

empty_packet!(
    /// `player_loaded` (769+): the client shows the world.
    PlayerLoaded,
    PlayerLoaded
);
empty_packet!(
    /// `client_tick_end` (768+).
    ClientTickEnd,
    ClientTickEnd
);

/// `chunk_batch_received`.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkBatchReceived {
    pub chunks_per_tick: f32,
}

impl Packet for ChunkBatchReceived {
    const KIND: PacketKind = PacketKind::ChunkBatchReceived;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            chunks_per_tick: r.f32()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_f32(self.chunks_per_tick);
        Ok(())
    }
}
