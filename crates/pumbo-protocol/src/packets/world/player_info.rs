//! The player list: `player_info_update` and its entries.

use uuid::Uuid;

use super::super::common::GameProfile;
use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Reader, WriteExt};

/// A chat session in `player_info_update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoChatSession {
    pub id: Uuid,
    pub expires_at: i64,
    pub key: Vec<u8>,
    pub signature: Vec<u8>,
}

/// One player in `player_info_update`; fields are present for the actions
/// of the packet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InfoEntry {
    pub id: Uuid,
    /// Add player: name and properties.
    pub profile: Option<GameProfile>,
    pub chat: Option<InfoChatSession>,
    pub game_mode: i32,
    pub listed: bool,
    pub latency: i32,
    pub display_name: Option<Text>,
    pub list_order: i32,
    pub show_hat: bool,
}

/// `player_info_update`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInfoUpdate {
    /// Action bits: 0x01 add, 0x02 chat session, 0x04 game mode, 0x08
    /// listed, 0x10 latency, 0x20 display name, 0x40 list order (768+),
    /// 0x80 show hat (769+).
    pub actions: u8,
    pub entries: Vec<InfoEntry>,
}

impl PlayerInfoUpdate {
    pub const ADD: u8 = 0x01;
    pub const CHAT: u8 = 0x02;
    pub const GAME_MODE: u8 = 0x04;
    pub const LISTED: u8 = 0x08;
    pub const LATENCY: u8 = 0x10;
    pub const DISPLAY_NAME: u8 = 0x20;
    pub const LIST_ORDER: u8 = 0x40;
    pub const HAT: u8 = 0x80;

    /// Actions this version knows.
    pub fn supported(ctx: &Ctx<'_>) -> u8 {
        let f = ctx.features;
        0x3F | if f.player_info_list_order {
            Self::LIST_ORDER
        } else {
            0
        } | if f.player_info_hat { Self::HAT } else { 0 }
    }
}

impl Packet for PlayerInfoUpdate {
    const KIND: PacketKind = PacketKind::PlayerInfoUpdate;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let actions = r.u8()?;
        if actions & !Self::supported(ctx) != 0 {
            return Err(DecodeError::Invalid("player info action"));
        }
        let n = r.count(4096, 16, "player info entries")?;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let mut e = InfoEntry {
                id: r.uuid()?,
                ..InfoEntry::default()
            };
            if actions & Self::ADD != 0 {
                let name = r.string(16)?;
                let properties = GameProfile::decode_properties(r)?;
                e.profile = Some(GameProfile {
                    id: e.id,
                    name,
                    properties,
                });
            }
            if actions & Self::CHAT != 0 {
                e.chat = r.option(|r| {
                    Ok(InfoChatSession {
                        id: r.uuid()?,
                        expires_at: r.i64()?,
                        key: r.byte_array(512)?.to_vec(),
                        signature: r.byte_array(4096)?.to_vec(),
                    })
                })?;
            }
            if actions & Self::GAME_MODE != 0 {
                e.game_mode = r.varint()?;
            }
            if actions & Self::LISTED != 0 {
                e.listed = r.bool()?;
            }
            if actions & Self::LATENCY != 0 {
                e.latency = r.varint()?;
            }
            if actions & Self::DISPLAY_NAME != 0 {
                e.display_name = r.option(|r| r.nbt_required(ctx.nbt))?;
            }
            if actions & Self::LIST_ORDER != 0 {
                e.list_order = r.varint()?;
            }
            if actions & Self::HAT != 0 {
                e.show_hat = r.bool()?;
            }
            entries.push(e);
        }
        Ok(Self { actions, entries })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        let actions = self.actions & Self::supported(ctx);
        out.put_u8(actions);
        out.put_len(self.entries.len(), 4096, "player info entries")?;
        for e in &self.entries {
            out.put_uuid(&e.id);
            if actions & Self::ADD != 0 {
                let p = e
                    .profile
                    .as_ref()
                    .ok_or(EncodeError::Invalid("add player without a profile"))?;
                out.put_string(&p.name, 16)?;
                p.encode_properties(out)?;
            }
            if actions & Self::CHAT != 0 {
                out.put_bool(e.chat.is_some());
                if let Some(c) = &e.chat {
                    out.put_uuid(&c.id);
                    out.put_i64(c.expires_at);
                    out.put_byte_array(&c.key, 512)?;
                    out.put_byte_array(&c.signature, 4096)?;
                }
            }
            if actions & Self::GAME_MODE != 0 {
                out.put_varint(e.game_mode);
            }
            if actions & Self::LISTED != 0 {
                out.put_bool(e.listed);
            }
            if actions & Self::LATENCY != 0 {
                out.put_varint(e.latency);
            }
            if actions & Self::DISPLAY_NAME != 0 {
                out.put_bool(e.display_name.is_some());
                if let Some(t) = &e.display_name {
                    out.put_nbt(Some(t))?;
                }
            }
            if actions & Self::LIST_ORDER != 0 {
                out.put_varint(e.list_order);
            }
            if actions & Self::HAT != 0 {
                out.put_bool(e.show_hat);
            }
        }
        Ok(())
    }
}
