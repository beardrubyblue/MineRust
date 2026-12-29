//! Protocol 767 Level Chunk With Light for a flat, section-aligned solid floor.
//! All state and biome IDs are supplied by the versioned server registries.
use crate::wire::{invalid, put_varint};
use std::io;

pub const LAYER: usize = 16 * 16;
const SECTION: usize = 16 * LAYER;
const LIGHT_BYTES: usize = SECTION / 2;

pub struct FlatColumn<'a> {
    pub sections: u8,
    pub solid_sections: u8,
    pub air: u16,
    pub foundation: u16,
    pub biome: u16,
    /// Last layer of the upper solid section. Index = z * 16 + x.
    pub surface: &'a [u16; LAYER],
}

impl FlatColumn<'_> {
    /// Returns an unframed packet including its ID, ready for the Play stream.
    pub fn encode(&self, x: i32, z: i32) -> io::Result<Vec<u8>> {
        // This flat encoder needs at most one 64-bit light mask word.
        if !(2..=61).contains(&self.sections)
            || !(1..self.sections).contains(&self.solid_sections)
            || self.air == self.foundation
            || self.surface.contains(&self.air)
        {
            return Err(invalid("invalid flat chunk geometry"));
        }
        let mut data = Vec::with_capacity(2400);
        for section in 0..self.sections {
            let solid = section < self.solid_sections;
            let count: u16 = if solid { SECTION as u16 } else { 0 };
            data.extend_from_slice(&count.to_be_bytes());
            if section + 1 == self.solid_sections {
                surface_section(&mut data, self.foundation, self.surface)?;
            } else {
                uniform(&mut data, if solid { self.foundation } else { self.air });
            }
            uniform(&mut data, self.biome);
        }
        let sky = self.sections - self.solid_sections + 1;
        let mut out = Vec::with_capacity(800 + data.len() + usize::from(sky) * (LIGHT_BYTES + 2));
        out.push(0x27);
        out.extend_from_slice(&x.to_be_bytes());
        out.extend_from_slice(&z.to_be_bytes());
        heightmaps(&mut out, self.sections, self.solid_sections);
        put_varint(&mut out, data.len() as i32);
        out.extend_from_slice(&data);
        out.push(0); // No block entities.
        light(&mut out, self.sections, self.solid_sections);
        Ok(out)
    }
}

fn uniform(out: &mut Vec<u8>, id: u16) {
    out.push(0); // zero bits per entry, one value
    put_varint(out, i32::from(id));
    out.push(0); // protocol 767 still carries the packed array length
}

fn surface_section(out: &mut Vec<u8>, base: u16, surface: &[u16; LAYER]) -> io::Result<()> {
    let mut palette = vec![base];
    let mut words = [0u64; LAYER / 16];
    for (index, &state) in surface.iter().enumerate() {
        let slot = match palette.iter().position(|&id| id == state) {
            Some(slot) => slot,
            None if palette.len() < 16 => {
                palette.push(state);
                palette.len() - 1
            }
            None => return Err(invalid("flat palette exceeds four bits")),
        };
        words[index / 16] |= (slot as u64) << (4 * (index % 16));
    }
    if palette.len() == 1 {
        uniform(out, base);
        return Ok(());
    }
    out.push(4); // minimum indirect block palette width
    put_varint(out, palette.len() as i32);
    for id in palette {
        put_varint(out, i32::from(id));
    }
    put_varint(out, (SECTION / 16) as i32);
    // The lower 15 layers all reference slot zero. X varies fastest, then Z, then Y.
    out.resize(out.len() + (SECTION - LAYER) / 2, 0);
    for word in words {
        out.extend_from_slice(&word.to_be_bytes());
    }
    Ok(())
}

fn heightmaps(out: &mut Vec<u8>, sections: u8, solid: u8) {
    let height = u64::from(solid) * 16;
    let bits = (usize::from(sections) * 16).ilog2() as usize + 1;
    let per_word = 64 / bits;
    out.push(10); // anonymous network NBT compound
    for name in ["WORLD_SURFACE", "MOTION_BLOCKING"] {
        out.push(12); // TAG_Long_Array
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(LAYER.div_ceil(per_word) as i32).to_be_bytes());
        for start in (0..LAYER).step_by(per_word) {
            // Packed values never straddle words. Leave unused high bits zero.
            let mut word = 0u64;
            for i in 0..per_word.min(LAYER - start) {
                word |= height << (bits * i);
            }
            out.extend_from_slice(&word.to_be_bytes());
        }
    }
    out.push(0);
}

fn light(out: &mut Vec<u8>, sections: u8, solid: u8) {
    // Bit 0 and bit sections+1 cover the bottom and top padding sections.
    let all = (1u64 << (sections + 2)) - 1;
    let dark = (1u64 << (solid + 1)) - 1;
    let sky = all ^ dark;
    for mask in [sky, 0, dark, all] {
        if mask == 0 {
            out.push(0);
        } else {
            out.push(1);
            out.extend_from_slice(&mask.to_be_bytes());
        }
    }
    put_varint(out, sky.count_ones() as i32);
    for _ in 0..sky.count_ones() {
        put_varint(out, LIGHT_BYTES as i32);
        out.resize(out.len() + LIGHT_BYTES, 0xff);
    }
    out.push(0); // No emitted block light.
}
