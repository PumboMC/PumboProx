//! Signed chat: the chat key, the signer, and the player's chat and commands.

use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::encoding::{AsDer, PublicKeyX509Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use pumbo_protocol::packets::play::{
    ArgumentSignature, Chat, ChatCommand, ChatCommandSigned, ChatSessionUpdate, CommandSuggestion,
    LastSeen,
};
use pumbo_protocol::types::Reader;
use uuid::Uuid;

use crate::client::ClientError;

use super::{Player, now_ms, rand_bytes};

/// A chat key pair; its public half must be signed by the services key the
/// server trusts.
pub struct ChatKey {
    pair: KeyPair,
    pub public_der: Vec<u8>,
}

impl ChatKey {
    pub fn generate() -> Result<Self, ClientError> {
        let pair = KeyPair::generate(KeySize::Rsa2048)
            .map_err(|_| ClientError::Protocol("key generation".into()))?;
        let der: PublicKeyX509Der<'static> = pair
            .public_key()
            .as_der()
            .map_err(|_| ClientError::Protocol("key encoding".into()))?;
        Ok(Self {
            public_der: der.as_ref().to_vec(),
            pair,
        })
    }

    /// What the services key signs (SHA1withRSA): profile UUID, expiry, key.
    pub fn signed_payload(&self, profile: Uuid, expires_at: i64) -> Vec<u8> {
        let mut out = profile.as_bytes().to_vec();
        out.extend_from_slice(&expires_at.to_be_bytes());
        out.extend_from_slice(&self.public_der);
        out
    }

    fn sign(&self, data: &[u8]) -> Result<Box<[u8; 256]>, ClientError> {
        let mut sig = Box::new([0u8; 256]);
        self.pair
            .sign(
                &RSA_PKCS1_SHA256,
                &aws_lc_rs::rand::SystemRandom::new(),
                data,
                sig.as_mut_slice(),
            )
            .map_err(|_| ClientError::Protocol("signing".into()))?;
        Ok(sig)
    }
}

/// The client side of signed chat: chain index and the last-seen window.
pub(super) struct Signer {
    key: ChatKey,
    sender: Uuid,
    session: Uuid,
    index: i32,
    window: [Option<[u8; 256]>; 20],
    tail: usize,
    offset: i32,
    last: Option<[u8; 256]>,
    last_timestamp: i64,
}

impl Signer {
    fn add_pending(&mut self, sig: [u8; 256]) {
        if self.last == Some(sig) {
            return;
        }
        if let Some(slot) = self.window.get_mut(self.tail) {
            *slot = Some(sig);
        }
        self.tail = (self.tail + 1) % 20;
        self.offset += 1;
        self.last = Some(sig);
    }

    /// The acknowledgement fields and the seen signatures, oldest first.
    fn update(&mut self) -> (LastSeen, Vec<[u8; 256]>) {
        let offset = std::mem::take(&mut self.offset);
        let mut bits = [0u8; 3];
        let mut seen = Vec::new();
        for i in 0..20 {
            if let Some(Some(sig)) = self.window.get((self.tail + i) % 20) {
                if let Some(b) = bits.get_mut(i / 8) {
                    *b |= 1 << (i % 8);
                }
                seen.push(*sig);
            }
        }
        // LastSeenMessages.computeChecksum: 31 * h + Arrays.hashCode(sig), 0 → 1.
        let mut h: i32 = 1;
        for sig in &seen {
            let mut a: i32 = 1;
            for b in sig {
                a = a.wrapping_mul(31).wrapping_add(i32::from(*b as i8));
            }
            h = h.wrapping_mul(31).wrapping_add(a);
        }
        let checksum = match h as u8 {
            0 => 1,
            c => c,
        };
        (
            LastSeen {
                offset,
                acknowledged: bits,
                checksum,
            },
            seen,
        )
    }

    fn timestamp(&mut self) -> i64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        self.last_timestamp = now.max(self.last_timestamp + 1);
        self.last_timestamp
    }

    /// Signature of one message body; advances the chain index.
    fn sign(
        &mut self,
        content: &str,
        timestamp: i64,
        salt: i64,
        seen: &[[u8; 256]],
    ) -> Result<Box<[u8; 256]>, ClientError> {
        let mut data = Vec::new();
        data.extend_from_slice(&1i32.to_be_bytes());
        data.extend_from_slice(self.sender.as_bytes());
        data.extend_from_slice(self.session.as_bytes());
        data.extend_from_slice(&self.index.to_be_bytes());
        data.extend_from_slice(&salt.to_be_bytes());
        data.extend_from_slice(&(timestamp / 1000).to_be_bytes());
        let bytes = content.as_bytes();
        data.extend_from_slice(&i32::try_from(bytes.len()).unwrap_or(0).to_be_bytes());
        data.extend_from_slice(bytes);
        data.extend_from_slice(&i32::try_from(seen.len()).unwrap_or(0).to_be_bytes());
        for s in seen {
            data.extend_from_slice(s);
        }
        self.index += 1;
        self.key.sign(&data)
    }
}

impl Player {
    /// `player_chat`: tracks signatures for the last-seen window.
    pub(super) fn player_chat(&mut self, payload: &[u8]) -> Result<(), ClientError> {
        let mut r = Reader::new(payload);
        // The global index came with the chat checksum (770, from recordings).
        if self.c.module().features().chat_checksum {
            r.varint()?;
        }
        r.uuid()?;
        r.varint()?;
        let signature = if r.bool()? {
            let mut s = [0u8; 256];
            s.copy_from_slice(r.take(256)?);
            Some(s)
        } else {
            None
        };
        self.chats.push(r.string(256)?);
        self.signed_chats += u32::from(signature.is_some());
        if let (Some(sig), Some(signer)) = (signature, self.signer.as_mut()) {
            signer.add_pending(sig);
        }
        Ok(())
    }

    /// Asks for tab completions of `text` (with the slash for a command);
    /// the answer lands in `suggestions` under the returned id.
    pub async fn request_suggestions(&mut self, text: &str) -> Result<i32, ClientError> {
        self.suggestion_id = self.suggestion_id.wrapping_add(1);
        self.c
            .send(&CommandSuggestion {
                id: self.suggestion_id,
                text: text.into(),
            })
            .await?;
        Ok(self.suggestion_id)
    }

    /// An unsigned command (no slash).
    pub async fn command(&mut self, command: &str) -> Result<(), ClientError> {
        self.until_play().await?;
        self.c
            .send(&ChatCommand {
                command: command.into(),
            })
            .await
    }

    /// Sends the chat session and signs chat from now on.
    pub async fn start_chat_session(
        &mut self,
        key: ChatKey,
        expires_at: i64,
        key_signature: Vec<u8>,
    ) -> Result<(), ClientError> {
        let session = Uuid::from_bytes(rand_bytes()?);
        self.c
            .send(&ChatSessionUpdate {
                session_id: session,
                expires_at,
                public_key: key.public_der.clone(),
                key_signature,
            })
            .await?;
        self.signer = Some(Signer {
            key,
            sender: pumbo_identity::offline_uuid(&self.opts.name),
            session,
            index: 0,
            window: [None; 20],
            tail: 0,
            offset: 0,
            last: None,
            last_timestamp: 0,
        });
        Ok(())
    }

    /// The UUID the signer signs as; set it before the session if the server
    /// knows the player under another UUID (e.g. forwarding).
    pub fn set_sender(&mut self, id: Uuid) {
        if let Some(s) = self.signer.as_mut() {
            s.sender = id;
        }
    }

    /// A chat message, signed when a chat session is on. `offset` overrides
    /// the acknowledgement count of an unsigned message (tests of `chat_ack`).
    pub async fn chat(&mut self, message: &str, offset: Option<i32>) -> Result<(), ClientError> {
        self.until_play().await?;
        let salt = i64::from_be_bytes(rand_bytes()?);
        let packet = match self.signer.as_mut() {
            Some(s) => {
                let timestamp = s.timestamp();
                let (last_seen, seen) = s.update();
                let signature = Some(s.sign(message, timestamp, salt, &seen)?);
                Chat {
                    message: message.into(),
                    timestamp,
                    salt,
                    signature,
                    last_seen,
                }
            }
            None => Chat {
                message: message.into(),
                timestamp: now_ms(),
                salt,
                signature: None,
                last_seen: LastSeen {
                    offset: offset.unwrap_or(0),
                    acknowledged: [0; 3],
                    checksum: 0,
                },
            },
        };
        self.c.send(&packet).await
    }

    /// A command with signed `message` arguments, e.g. `msg Bob hi` with
    /// `[("message", "hi")]`. Without a chat session the signatures are zeros.
    pub async fn signed_command(
        &mut self,
        command: &str,
        args: &[(&str, &str)],
        offset: Option<i32>,
    ) -> Result<(), ClientError> {
        self.until_play().await?;
        let salt = i64::from_be_bytes(rand_bytes()?);
        let packet = match self.signer.as_mut() {
            Some(s) => {
                let timestamp = s.timestamp();
                let (last_seen, seen) = s.update();
                let mut arguments = Vec::new();
                for (name, value) in args {
                    arguments.push(ArgumentSignature {
                        name: (*name).into(),
                        signature: s.sign(value, timestamp, salt, &seen)?,
                    });
                }
                ChatCommandSigned {
                    command: command.into(),
                    timestamp,
                    salt,
                    arguments,
                    last_seen,
                }
            }
            None => ChatCommandSigned {
                command: command.into(),
                timestamp: now_ms(),
                salt,
                arguments: args
                    .iter()
                    .map(|(name, _)| ArgumentSignature {
                        name: (*name).into(),
                        signature: Box::new([0; 256]),
                    })
                    .collect(),
                last_seen: LastSeen {
                    offset: offset.unwrap_or(0),
                    acknowledged: [0; 3],
                    checksum: 0,
                },
            },
        };
        self.c.send(&packet).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_seen_window() -> Result<(), ClientError> {
        let mut s = Signer {
            key: ChatKey::generate()?,
            sender: Uuid::nil(),
            session: Uuid::nil(),
            index: 0,
            window: [None; 20],
            tail: 0,
            offset: 0,
            last: None,
            last_timestamp: 0,
        };
        let (empty, seen) = s.update();
        assert_eq!(
            (empty.offset, empty.acknowledged, seen.len()),
            (0, [0; 3], 0)
        );
        s.add_pending([1; 256]);
        s.add_pending([1; 256]); // the same message twice counts once
        s.add_pending([2; 256]);
        let (u, seen) = s.update();
        assert_eq!(u.offset, 2);
        // Oldest first: the window starts at the tail.
        assert_eq!(u.acknowledged, [0, 0, 0b0000_1100]);
        assert_eq!(seen.len(), 2);
        assert_ne!(u.checksum, 0);
        Ok(())
    }
}
