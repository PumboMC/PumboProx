//! Chat and commands both ways: suggestions, system chat, signed chat and its acknowledgement.

use uuid::Uuid;

use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, MAX_STRING, Reader, WriteExt};

/// One suggestion.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub text: String,
    pub tooltip: Option<Text>,
}

/// `command_suggestions` (Tab completion answer).
#[derive(Debug, Clone, PartialEq)]
pub struct CommandSuggestions {
    pub id: i32,
    pub start: i32,
    pub length: i32,
    pub matches: Vec<Suggestion>,
}

impl Packet for CommandSuggestions {
    const KIND: PacketKind = PacketKind::CommandSuggestions;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let id = r.varint()?;
        let start = r.varint()?;
        let length = r.varint()?;
        let n = r.count(1 << 16, 2, "suggestions")?;
        let mut matches = Vec::with_capacity(n);
        for _ in 0..n {
            matches.push(Suggestion {
                text: r.string(MAX_STRING)?,
                tooltip: r.option(|r| r.nbt_required(ctx.nbt))?,
            });
        }
        Ok(Self {
            id,
            start,
            length,
            matches,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.id);
        out.put_varint(self.start);
        out.put_varint(self.length);
        out.put_len(self.matches.len(), 1 << 16, "suggestions")?;
        for m in &self.matches {
            out.put_string(&m.text, MAX_STRING)?;
            out.put_bool(m.tooltip.is_some());
            if let Some(t) = &m.tooltip {
                out.put_nbt(Some(t))?;
            }
        }
        Ok(())
    }
}

/// `system_chat`.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemChat {
    pub content: Text,
    pub overlay: bool,
}

impl Packet for SystemChat {
    const KIND: PacketKind = PacketKind::SystemChat;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            content: r.nbt_required(ctx.nbt)?,
            overlay: r.bool()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_nbt(Some(&self.content))?;
        out.put_bool(self.overlay);
        Ok(())
    }
}

/// `chat_command` (unsigned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCommand {
    pub command: String,
}

impl Packet for ChatCommand {
    const KIND: PacketKind = PacketKind::ChatCommand;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            command: r.string(MAX_STRING)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_string(&self.command, MAX_STRING)
    }
}

/// Acknowledgement fields of signed chat (§2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSeen {
    pub offset: i32,
    /// Fixed BitSet of the 20 last seen messages.
    pub acknowledged: [u8; 3],
    /// From 770.
    pub checksum: u8,
}

impl LastSeen {
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let offset = r.varint()?;
        let mut acknowledged = [0u8; 3];
        acknowledged.copy_from_slice(r.fixed_bitset(20)?);
        let checksum = if ctx.features.chat_checksum {
            r.u8()?
        } else {
            0
        };
        Ok(Self {
            offset,
            acknowledged,
            checksum,
        })
    }

    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) {
        out.put_varint(self.offset);
        out.put_bytes(&self.acknowledged);
        if ctx.features.chat_checksum {
            out.put_u8(self.checksum);
        }
    }
}

/// One signed command argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentSignature {
    pub name: String,
    pub signature: Box<[u8; 256]>,
}

fn signature(r: &mut Reader<'_>) -> Result<Box<[u8; 256]>, DecodeError> {
    let mut s = Box::new([0u8; 256]);
    s.copy_from_slice(r.take(256)?);
    Ok(s)
}

/// `chat_command_signed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCommandSigned {
    pub command: String,
    pub timestamp: i64,
    pub salt: i64,
    pub arguments: Vec<ArgumentSignature>,
    pub last_seen: LastSeen,
}

impl Packet for ChatCommandSigned {
    const KIND: PacketKind = PacketKind::ChatCommandSigned;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let command = r.string(MAX_STRING)?;
        let timestamp = r.i64()?;
        let salt = r.i64()?;
        let n = r.count(8, 257, "argument signatures")?;
        let mut arguments = Vec::with_capacity(n);
        for _ in 0..n {
            arguments.push(ArgumentSignature {
                name: r.string(16)?,
                signature: signature(r)?,
            });
        }
        Ok(Self {
            command,
            timestamp,
            salt,
            arguments,
            last_seen: LastSeen::decode(r, ctx)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_string(&self.command, MAX_STRING)?;
        out.put_i64(self.timestamp);
        out.put_i64(self.salt);
        out.put_len(self.arguments.len(), 8, "argument signatures")?;
        for a in &self.arguments {
            out.put_string(&a.name, 16)?;
            out.put_bytes(a.signature.as_slice());
        }
        self.last_seen.encode(out, ctx);
        Ok(())
    }
}

/// `chat` (a chat message from the client).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    pub message: String,
    pub timestamp: i64,
    pub salt: i64,
    pub signature: Option<Box<[u8; 256]>>,
    pub last_seen: LastSeen,
}

impl Packet for Chat {
    const KIND: PacketKind = PacketKind::Chat;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            message: r.string(256)?,
            timestamp: r.i64()?,
            salt: r.i64()?,
            signature: r.option(signature)?,
            last_seen: LastSeen::decode(r, ctx)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_string(&self.message, 256)?;
        out.put_i64(self.timestamp);
        out.put_i64(self.salt);
        out.put_bool(self.signature.is_some());
        if let Some(s) = &self.signature {
            out.put_bytes(s.as_slice());
        }
        self.last_seen.encode(out, ctx);
        Ok(())
    }
}

/// `chat_ack` (Message Acknowledgment): what the proxy sends in place of a
/// cancelled message (§2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAck {
    pub offset: i32,
}

impl Packet for ChatAck {
    const KIND: PacketKind = PacketKind::ChatAck;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            offset: r.varint()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.offset);
        Ok(())
    }
}

/// `chat_session_update` (Player Session).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSessionUpdate {
    pub session_id: Uuid,
    pub expires_at: i64,
    pub public_key: Vec<u8>,
    pub key_signature: Vec<u8>,
}

impl Packet for ChatSessionUpdate {
    const KIND: PacketKind = PacketKind::ChatSessionUpdate;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            session_id: r.uuid()?,
            expires_at: r.i64()?,
            public_key: r.byte_array(512)?.to_vec(),
            key_signature: r.byte_array(4096)?.to_vec(),
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_uuid(&self.session_id);
        out.put_i64(self.expires_at);
        out.put_byte_array(&self.public_key, 512)?;
        out.put_byte_array(&self.key_signature, 4096)
    }
}

/// `command_suggestion` (Tab completion request).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSuggestion {
    pub id: i32,
    pub text: String,
}

impl Packet for CommandSuggestion {
    const KIND: PacketKind = PacketKind::CommandSuggestion;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            id: r.varint()?,
            text: r.string(32_500)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.id);
        out.put_string(&self.text, 32_500)
    }
}
