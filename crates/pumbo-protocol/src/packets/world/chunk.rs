//! Chunks and their light, the chunk cache center and chunk batches.

use super::super::common::empty_packet;
use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, Reader, WriteExt};

/// Longest BitSet we read (in longs); chunk light masks need one.
const MAX_BITSET_LONGS: usize = 64;
/// Sections, light arrays and block entities in one chunk packet.
const MAX_CHUNK_ITEMS: usize = 4096;
const LIGHT_ARRAY: usize = 2048;
/// Chunk section data from a backend may be large; ours is small.
const MAX_SECTION_BYTES: usize = 2 * 1024 * 1024;

fn bitset(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Vec<i64>, DecodeError> {
    if !ctx.features.bitset_bytes {
        return r.bitset(MAX_BITSET_LONGS);
    }
    let bytes = r.byte_array(MAX_BITSET_LONGS * 8)?;
    Ok(bytes
        .chunks(8)
        .map(|c| {
            let mut b = [0u8; 8];
            for (d, s) in b.iter_mut().zip(c) {
                *d = *s;
            }
            i64::from_le_bytes(b)
        })
        .collect())
}

fn put_bitset(out: &mut Vec<u8>, longs: &[i64], ctx: &Ctx<'_>) -> Result<(), EncodeError> {
    if !ctx.features.bitset_bytes {
        return out.put_bitset(longs, MAX_BITSET_LONGS);
    }
    let mut bytes: Vec<u8> = longs.iter().flat_map(|l| l.to_le_bytes()).collect();
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    out.put_byte_array(&bytes, MAX_BITSET_LONGS * 8)
}

/// `set_chunk_cache_center`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetChunkCacheCenter {
    pub x: i32,
    pub z: i32,
}

impl Packet for SetChunkCacheCenter {
    const KIND: PacketKind = PacketKind::SetChunkCacheCenter;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            x: r.varint()?,
            z: r.varint()?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.x);
        out.put_varint(self.z);
        Ok(())
    }
}

empty_packet!(
    /// `chunk_batch_start`.
    ChunkBatchStart,
    ChunkBatchStart
);

/// `chunk_batch_finished`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkBatchFinished {
    pub size: i32,
}

impl Packet for ChunkBatchFinished {
    const KIND: PacketKind = PacketKind::ChunkBatchFinished;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self { size: r.varint()? })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.size);
        Ok(())
    }
}

/// Heightmaps of a chunk: NBT before 770, a list of (type, longs) after.
#[derive(Debug, Clone, PartialEq)]
pub enum Heightmaps {
    Nbt(Text),
    List(Vec<(i32, Vec<i64>)>),
}

/// A block entity in a chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkBlockEntity {
    /// Section-relative x in the high nibble, z in the low one.
    pub xz: u8,
    pub y: i16,
    pub kind: i32,
    pub data: Option<Text>,
}

/// Light of a chunk: masks over the sections plus one below and one above
/// the world, and 2048-byte nibble arrays for the set bits of the first two.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LightData {
    pub sky_mask: Vec<i64>,
    pub block_mask: Vec<i64>,
    pub empty_sky_mask: Vec<i64>,
    pub empty_block_mask: Vec<i64>,
    pub sky: Vec<Vec<u8>>,
    pub block: Vec<Vec<u8>>,
}

fn light_arrays(r: &mut Reader<'_>) -> Result<Vec<Vec<u8>>, DecodeError> {
    let n = r.count(MAX_CHUNK_ITEMS, 1, "light arrays")?;
    (0..n)
        .map(|_| Ok(r.byte_array(LIGHT_ARRAY)?.to_vec()))
        .collect()
}

fn put_light_arrays(out: &mut Vec<u8>, arrays: &[Vec<u8>]) -> Result<(), EncodeError> {
    out.put_len(arrays.len(), MAX_CHUNK_ITEMS, "light arrays")?;
    for a in arrays {
        out.put_byte_array(a, LIGHT_ARRAY)?;
    }
    Ok(())
}

impl LightData {
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            sky_mask: bitset(r, ctx)?,
            block_mask: bitset(r, ctx)?,
            empty_sky_mask: bitset(r, ctx)?,
            empty_block_mask: bitset(r, ctx)?,
            sky: light_arrays(r)?,
            block: light_arrays(r)?,
        })
    }

    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        put_bitset(out, &self.sky_mask, ctx)?;
        put_bitset(out, &self.block_mask, ctx)?;
        put_bitset(out, &self.empty_sky_mask, ctx)?;
        put_bitset(out, &self.empty_block_mask, ctx)?;
        put_light_arrays(out, &self.sky)?;
        put_light_arrays(out, &self.block)
    }
}

/// `level_chunk_with_light`. The sections stay bytes here; their format per
/// version is in `pumbo-virtual` (vanilla 770 pads them with zeros, so a
/// parsed form would not give the same bytes back).
#[derive(Debug, Clone, PartialEq)]
pub struct LevelChunkWithLight {
    pub x: i32,
    pub z: i32,
    pub heightmaps: Heightmaps,
    pub sections: Vec<u8>,
    pub block_entities: Vec<ChunkBlockEntity>,
    pub light: LightData,
}

impl Packet for LevelChunkWithLight {
    const KIND: PacketKind = PacketKind::LevelChunkWithLight;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let x = r.i32()?;
        let z = r.i32()?;
        let heightmaps = if ctx.features.chunk_heightmaps_list {
            let n = r.count(64, 2, "heightmaps")?;
            Heightmaps::List(
                (0..n)
                    .map(|_| Ok((r.varint()?, r.bitset(MAX_CHUNK_ITEMS)?)))
                    .collect::<Result<_, DecodeError>>()?,
            )
        } else {
            Heightmaps::Nbt(r.nbt_required(ctx.nbt)?)
        };
        let sections = r.byte_array(MAX_SECTION_BYTES)?.to_vec();
        let n = r.count(MAX_CHUNK_ITEMS * 16, 4, "block entities")?;
        let block_entities = (0..n)
            .map(|_| {
                Ok(ChunkBlockEntity {
                    xz: r.u8()?,
                    y: r.i16()?,
                    kind: r.varint()?,
                    data: r.nbt(ctx.nbt)?,
                })
            })
            .collect::<Result<_, DecodeError>>()?;
        Ok(Self {
            x,
            z,
            heightmaps,
            sections,
            block_entities,
            light: LightData::decode(r, ctx)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_i32(self.x);
        out.put_i32(self.z);
        match (&self.heightmaps, ctx.features.chunk_heightmaps_list) {
            (Heightmaps::List(maps), true) => {
                out.put_len(maps.len(), 64, "heightmaps")?;
                for (kind, longs) in maps {
                    out.put_varint(*kind);
                    out.put_bitset(longs, MAX_CHUNK_ITEMS)?;
                }
            }
            (Heightmaps::Nbt(tag), false) => out.put_nbt(Some(tag))?,
            _ => return Err(EncodeError::Invalid("heightmaps in the wrong format")),
        }
        out.put_byte_array(&self.sections, MAX_SECTION_BYTES)?;
        out.put_len(
            self.block_entities.len(),
            MAX_CHUNK_ITEMS * 16,
            "block entities",
        )?;
        for b in &self.block_entities {
            out.put_u8(b.xz);
            out.put_i16(b.y);
            out.put_varint(b.kind);
            out.put_nbt(b.data.as_ref())?;
        }
        self.light.encode(out, ctx)
    }
}

/// `forget_level_chunk`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgetLevelChunk {
    pub x: i32,
    pub z: i32,
}

impl Packet for ForgetLevelChunk {
    const KIND: PacketKind = PacketKind::ForgetLevelChunk;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        let z = r.i32()?;
        Ok(Self { x: r.i32()?, z })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_i32(self.z);
        out.put_i32(self.x);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitset_bytes_trim_zeros() {
        use crate::Direction;
        use crate::packets::test_support::TestVersion;
        let v = TestVersion(777, Vec::new());
        let ctx = Ctx::new(&v, Direction::Clientbound);
        let mut out = Vec::new();
        put_bitset(&mut out, &[0x0601, 0], &ctx).unwrap();
        // Pumpkin's test vector for 26.3: length, then little-endian bytes.
        assert_eq!(out, vec![2, 0x01, 0x06]);
        assert_eq!(bitset(&mut Reader::new(&out), &ctx).unwrap(), vec![0x0601]);
    }
}
