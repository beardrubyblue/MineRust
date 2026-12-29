//! Deterministic MineRust test platform. The floor continues past the player border.
use crate::registry::{FlatWorld, Registries, StateId};
use minerust_protocol::chunk::{FlatColumn, LAYER};
use std::io;

pub const SPAWN_Y: i32 = 64;
pub const DIAMETER: u16 = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    /// Concentric Chebyshev rings, starting with the player's own column.
    pub fn spawn_window(radius: u8) -> impl Iterator<Item = Self> {
        (0..=i32::from(radius)).flat_map(|ring| {
            (-ring..=ring).flat_map(move |z| {
                (-ring..=ring)
                    .filter(move |x| x.abs().max(z.abs()) == ring)
                    .map(move |x| Self { x, z })
            })
        })
    }

    pub fn packet(self, registries: &Registries) -> io::Result<Vec<u8>> {
        let d = registries.dimension();
        let blocks = registries.flat();
        let x = self.x.checked_mul(16).ok_or_else(bad_coordinate)?;
        let z = self.z.checked_mul(16).ok_or_else(bad_coordinate)?;
        let surface = std::array::from_fn::<_, LAYER, _>(|i| {
            blocks
                .surface_at(x + (i % 16) as i32, z + (i / 16) as i32)
                .0
        });
        FlatColumn {
            sections: (d.height / 16) as u8,
            solid_sections: ((SPAWN_Y - i32::from(d.min_y)) / 16) as u8,
            air: blocks.air.0,
            foundation: blocks.foundation.0,
            biome: blocks.biome.0,
            surface: &surface,
        }
        .encode(self.x, self.z)
    }
}

fn bad_coordinate() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "chunk coordinate out of range")
}

impl FlatWorld {
    fn surface_at(&self, x: i32, z: i32) -> StateId {
        let (dx, dz) = (x.unsigned_abs(), z.unsigned_abs());
        let center = dx.saturating_add(dz);
        if center <= 2 {
            self.spawn
        } else if center == 3 {
            self.stripe
        } else if dx <= 2 || dz <= 2 {
            // Width five. The white crossbars are aligned to world coordinates.
            let along = if dx <= 2 { z } else { x };
            if along.rem_euclid(16) == 0 {
                self.stripe
            } else {
                self.path
            }
        } else {
            self.surface
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn spawn_rings_cover_every_column_once_and_start_at_the_player() {
        for radius in 2..=4 {
            let mut seen = HashSet::new();
            let mut last_ring = 0;
            for pos in ChunkPos::spawn_window(radius) {
                let ring = pos.x.abs().max(pos.z.abs());
                assert!(ring >= last_ring && ring <= i32::from(radius));
                if ring != last_ring {
                    assert_eq!(seen.len(), (2 * ring as usize - 1).pow(2));
                }
                assert!(seen.insert(pos));
                last_ring = ring;
            }
            assert_eq!(seen.len(), (2 * usize::from(radius) + 1).pow(2));
        }
    }

    #[test]
    fn the_entire_border_and_its_view_margin_have_valid_chunk_coordinates() {
        let registries = Registries::load().unwrap();
        for z in -12..=11 {
            for x in -12..=11 {
                let chunk = ChunkPos { x, z }.packet(&registries).unwrap();
                assert_eq!(&chunk[1..5], &x.to_be_bytes());
                assert_eq!(&chunk[5..9], &z.to_be_bytes());
                assert!(chunk.len() < 40 * 1024);
            }
        }
        for x in [i32::MIN, i32::MAX] {
            assert!(ChunkPos { x, z: 0 }.packet(&registries).is_err());
            assert!(ChunkPos { x: 0, z: x }.packet(&registries).is_err());
        }
    }

    #[test]
    fn roads_and_distance_marks_continue_on_both_sides_of_zero() {
        let registries = Registries::load().unwrap();
        let ids = registries.flat();
        for axis in -192..192 {
            for across in -3..=3 {
                let d = i32::abs(axis) + i32::abs(across);
                let state = match (d, across) {
                    (0..=2, _) => ids.spawn,
                    (3, _) => ids.stripe,
                    (_, -3 | 3) if axis.abs() >= 3 => ids.surface,
                    _ if axis != 0 && axis % 16 == 0 => ids.stripe,
                    _ => ids.path,
                };
                assert_eq!(ids.surface_at(axis, across), state, "{axis} {across}");
                assert_eq!(ids.surface_at(across, axis), state);
            }
        }
        assert_eq!(ids.surface_at(i32::MIN, i32::MIN), ids.surface);
    }
}
