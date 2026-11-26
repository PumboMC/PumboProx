//! What the player sees on screen: titles, boss bars, the tab list header and footer, dialogs.

use uuid::Uuid;

use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Reader, WriteExt};

macro_rules! text_packet {
    ($(#[$doc:meta])* $name:ident, $kind:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            pub text: Text,
        }

        impl Packet for $name {
            const KIND: PacketKind = PacketKind::$kind;
            fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
                Ok(Self {
                    text: r.nbt_required(ctx.nbt)?,
                })
            }
            fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
                out.put_nbt(Some(&self.text))
            }
        }
    };
}

text_packet!(
    /// `set_title_text`.
    SetTitleText,
    SetTitleText
);
text_packet!(
    /// `set_subtitle_text`.
    SetSubtitleText,
    SetSubtitleText
);
text_packet!(
    /// `set_action_bar_text`.
    SetActionBarText,
    SetActionBarText
);

/// `set_titles_animation` (ticks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTitlesAnimation {
    pub fade_in: i32,
    pub stay: i32,
    pub fade_out: i32,
}

impl Packet for SetTitlesAnimation {
    const KIND: PacketKind = PacketKind::SetTitlesAnimation;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            fade_in: r.i32()?,
            stay: r.i32()?,
            fade_out: r.i32()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_i32(self.fade_in);
        out.put_i32(self.stay);
        out.put_i32(self.fade_out);
        Ok(())
    }
}

/// `clear_titles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearTitles {
    pub reset: bool,
}

impl Packet for ClearTitles {
    const KIND: PacketKind = PacketKind::ClearTitles;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self { reset: r.bool()? })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_bool(self.reset);
        Ok(())
    }
}

/// Boss bar operation.
#[derive(Debug, Clone, PartialEq)]
pub enum BossAction {
    Add {
        title: Text,
        progress: f32,
        color: i32,
        overlay: i32,
        flags: u8,
    },
    Remove,
    UpdateProgress(f32),
    UpdateTitle(Text),
    UpdateStyle {
        color: i32,
        overlay: i32,
    },
    UpdateFlags(u8),
}

/// `boss_event`.
#[derive(Debug, Clone, PartialEq)]
pub struct BossEvent {
    pub id: Uuid,
    pub action: BossAction,
}

impl Packet for BossEvent {
    const KIND: PacketKind = PacketKind::BossEvent;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let id = r.uuid()?;
        let action = match r.varint()? {
            0 => BossAction::Add {
                title: r.nbt_required(ctx.nbt)?,
                progress: r.f32()?,
                color: r.varint()?,
                overlay: r.varint()?,
                flags: r.u8()?,
            },
            1 => BossAction::Remove,
            2 => BossAction::UpdateProgress(r.f32()?),
            3 => BossAction::UpdateTitle(r.nbt_required(ctx.nbt)?),
            4 => BossAction::UpdateStyle {
                color: r.varint()?,
                overlay: r.varint()?,
            },
            5 => BossAction::UpdateFlags(r.u8()?),
            _ => return Err(DecodeError::Invalid("boss bar action")),
        };
        Ok(Self { id, action })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_uuid(&self.id);
        match &self.action {
            BossAction::Add {
                title,
                progress,
                color,
                overlay,
                flags,
            } => {
                out.put_varint(0);
                out.put_nbt(Some(title))?;
                out.put_f32(*progress);
                out.put_varint(*color);
                out.put_varint(*overlay);
                out.put_u8(*flags);
            }
            BossAction::Remove => out.put_varint(1),
            BossAction::UpdateProgress(p) => {
                out.put_varint(2);
                out.put_f32(*p);
            }
            BossAction::UpdateTitle(t) => {
                out.put_varint(3);
                out.put_nbt(Some(t))?;
            }
            BossAction::UpdateStyle { color, overlay } => {
                out.put_varint(4);
                out.put_varint(*color);
                out.put_varint(*overlay);
            }
            BossAction::UpdateFlags(f) => {
                out.put_varint(5);
                out.put_u8(*f);
            }
        }
        Ok(())
    }
}

/// `tab_list` (header and footer).
#[derive(Debug, Clone, PartialEq)]
pub struct TabList {
    pub header: Text,
    pub footer: Text,
}

impl Packet for TabList {
    const KIND: PacketKind = PacketKind::TabList;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            header: r.nbt_required(ctx.nbt)?,
            footer: r.nbt_required(ctx.nbt)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_nbt(Some(&self.header))?;
        out.put_nbt(Some(&self.footer))
    }
}

/// A dialog: registry entry or inline definition.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogRef {
    Registry(i32),
    Inline(Text),
}

/// `show_dialog` in play (771+).
#[derive(Debug, Clone, PartialEq)]
pub struct ShowDialog {
    pub dialog: DialogRef,
}

impl Packet for ShowDialog {
    const KIND: PacketKind = PacketKind::ShowDialog;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let id = r.varint()?;
        let dialog = if id == 0 {
            DialogRef::Inline(r.nbt_required(ctx.nbt)?)
        } else {
            DialogRef::Registry(id.wrapping_sub(1))
        };
        Ok(Self { dialog })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        match &self.dialog {
            DialogRef::Inline(t) => {
                out.put_varint(0);
                out.put_nbt(Some(t))?;
            }
            DialogRef::Registry(id) => out.put_varint(id.wrapping_add(1)),
        }
        Ok(())
    }
}
