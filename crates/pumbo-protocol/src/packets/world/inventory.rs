//! Maps, item stacks, inventory slots and the held slot.

use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, MAX_STRING, Reader, WriteExt};

/// A decoration on a map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapIcon {
    pub kind: i32,
    pub x: i8,
    pub z: i8,
    pub direction: u8,
    pub name: Option<Text>,
}

/// Changed pixels of a map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPatch {
    pub columns: u8,
    pub rows: u8,
    pub x: u8,
    pub z: u8,
    pub colors: Vec<u8>,
}

/// `map_item_data`; the same layout in 767–777.
#[derive(Debug, Clone, PartialEq)]
pub struct MapItemData {
    pub map_id: i32,
    pub scale: i8,
    pub locked: bool,
    pub icons: Option<Vec<MapIcon>>,
    pub patch: Option<MapPatch>,
}

impl Packet for MapItemData {
    const KIND: PacketKind = PacketKind::MapItemData;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let map_id = r.varint()?;
        let scale = r.i8()?;
        let locked = r.bool()?;
        let icons = r.option(|r| {
            let n = r.count(1024, 5, "map icons")?;
            (0..n)
                .map(|_| {
                    Ok(MapIcon {
                        kind: r.varint()?,
                        x: r.i8()?,
                        z: r.i8()?,
                        direction: r.u8()?,
                        name: r.option(|r| r.nbt_required(ctx.nbt))?,
                    })
                })
                .collect::<Result<Vec<_>, DecodeError>>()
        })?;
        let columns = r.u8()?;
        let patch = if columns == 0 {
            None
        } else {
            Some(MapPatch {
                columns,
                rows: r.u8()?,
                x: r.u8()?,
                z: r.u8()?,
                colors: r.byte_array(128 * 128)?.to_vec(),
            })
        };
        Ok(Self {
            map_id,
            scale,
            locked,
            icons,
            patch,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.map_id);
        out.put_i8(self.scale);
        out.put_bool(self.locked);
        out.put_bool(self.icons.is_some());
        if let Some(icons) = &self.icons {
            out.put_len(icons.len(), 1024, "map icons")?;
            for i in icons {
                out.put_varint(i.kind);
                out.put_i8(i.x);
                out.put_i8(i.z);
                out.put_u8(i.direction);
                out.put_bool(i.name.is_some());
                if let Some(n) = &i.name {
                    out.put_nbt(Some(n))?;
                }
            }
        }
        match &self.patch {
            None => out.put_u8(0),
            Some(p) => {
                out.put_u8(p.columns);
                out.put_u8(p.rows);
                out.put_u8(p.x);
                out.put_u8(p.z);
                out.put_byte_array(&p.colors, 128 * 128)?;
            }
        }
        Ok(())
    }
}

/// An item stack as it goes over the wire (1.20.5+): count, then item ID and
/// component patches. The components stay bytes: their layout depends on the
/// component type.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemStack {
    pub count: i32,
    pub item: i32,
    /// Components added and removed, and their encoded data.
    pub added: i32,
    pub removed: i32,
    pub components: Vec<u8>,
}

impl ItemStack {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let count = r.varint()?;
        if count <= 0 {
            return Ok(Self::default());
        }
        Ok(Self {
            count,
            item: r.varint()?,
            added: r.varint()?,
            removed: r.varint()?,
            components: r.rest_max(MAX_STRING, "item components")?.to_vec(),
        })
    }

    fn encode(&self, out: &mut Vec<u8>) {
        out.put_varint(self.count.max(0));
        if self.count > 0 {
            out.put_varint(self.item);
            out.put_varint(self.added);
            out.put_varint(self.removed);
            out.put_bytes(&self.components);
        }
    }
}

/// `container_set_slot`. The container ID is a byte before 768 and a VarInt
/// after; both are one byte for the player's inventory (0) and other IDs
/// below 128.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerSetSlot {
    pub container: i32,
    pub state_id: i32,
    pub slot: i16,
    pub item: ItemStack,
}

impl Packet for ContainerSetSlot {
    const KIND: PacketKind = PacketKind::ContainerSetSlot;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            container: i32::from(r.u8()?),
            state_id: r.varint()?,
            slot: r.i16()?,
            item: ItemStack::decode(r)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        if !(0..128).contains(&self.container) {
            return Err(EncodeError::Invalid("container ID over 127"));
        }
        out.put_u8(self.container as u8);
        out.put_varint(self.state_id);
        out.put_i16(self.slot);
        self.item.encode(out);
        Ok(())
    }
}

/// `set_held_slot`. A byte before 770 and a VarInt after: the same byte for
/// hotbar slots 0–8, the only values the proxy sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetHeldSlot {
    pub slot: u8,
}

impl Packet for SetHeldSlot {
    const KIND: PacketKind = PacketKind::SetHeldSlot;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        let slot = r.u8()?;
        if slot > 8 {
            return Err(DecodeError::Invalid("hotbar slot"));
        }
        Ok(Self { slot })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        if self.slot > 8 {
            return Err(EncodeError::Invalid("hotbar slot"));
        }
        out.put_u8(self.slot);
        Ok(())
    }
}
