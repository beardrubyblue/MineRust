//! Immutable, version-specific IDs shared by Configuration and the flat world.
//! Loading is local and must succeed before the server binds a socket.
mod schema;
#[cfg(test)]
mod tests;
mod validate;

pub(crate) use schema::{Block, Dimension, Registry, StateId, TagGroup};
use schema::{Snapshot, sha256};
use std::{fmt, io};

const BYTES: &[u8] = include_bytes!("../data/1.21.1/registries.json");
const SHA256: &str = include_str!("../data/1.21.1/registries.sha256");
const BIOMES: &str = "minecraft:worldgen/biome";
const DIMENSIONS: &str = "minecraft:dimension_type";
const BLOCKS: &str = "minecraft:block";

fn invalid(reason: impl fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("Реестры Minecraft · {reason}"),
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BiomeId(pub u16);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DimensionId(pub u16);

pub(crate) struct FlatWorld {
    pub dimension: DimensionId,
    pub biome: BiomeId,
    pub air: StateId,
    pub foundation: StateId,
    pub surface: StateId,
    pub path: StateId,
    pub stripe: StateId,
    pub spawn: StateId,
}

pub struct Registries {
    data: Snapshot,
    world: FlatWorld,
}

impl Snapshot {
    fn registry(&self, key: &str) -> io::Result<&Registry> {
        self.synchronized
            .iter()
            .find(|r| r.key == key)
            .ok_or_else(|| invalid(format!("отсутствует реестр {key}")))
    }

    fn entry_id(&self, registry: &str, name: &str) -> io::Result<u16> {
        self.registry(registry)?
            .entries
            .iter()
            .position(|key| key == name)
            .and_then(|i| u16::try_from(i).ok())
            .ok_or_else(|| invalid(format!("{registry} · нет записи {name}")))
    }

    fn block(&self, name: &str) -> io::Result<&Block> {
        self.blocks
            .iter()
            .find(|b| b.key == name)
            .ok_or_else(|| invalid(format!("нет блока {name}")))
    }

    fn tagged(&self, registry: &str, tag: &str, id: u16) -> bool {
        self.tags
            .iter()
            .find(|g| g.registry == registry)
            .and_then(|g| g.tags.iter().find(|t| t.key == tag))
            .is_some_and(|t| t.ids.contains(&id))
    }

    fn flat_world(&self) -> io::Result<FlatWorld> {
        let dimension = DimensionId(self.entry_id(DIMENSIONS, "minecraft:overworld")?);
        let biome = BiomeId(self.entry_id(BIOMES, "minecraft:plains")?);
        let geometry = self
            .dimensions
            .get(usize::from(dimension.0))
            .ok_or_else(|| invalid("нет параметров обычного мира"))?;
        if (geometry.min_y, geometry.height, geometry.skylight) != (-64, 384, true)
            || !self.tagged(BIOMES, "minecraft:is_overworld", biome.0)
        {
            return Err(invalid("неверные параметры обычного мира или биома равнин"));
        }
        let air = self.block("minecraft:air")?;
        let surface = self.block("minecraft:grass_block")?;
        if !self.tagged(BLOCKS, "minecraft:air", air.id.0)
            || !self.tagged(BLOCKS, "minecraft:dirt", surface.id.0)
        {
            return Err(invalid("неверные теги воздуха или поверхности"));
        }
        Ok(FlatWorld {
            dimension,
            biome,
            air: air.default,
            foundation: self.block("minecraft:stone")?.default,
            surface: surface.default,
            path: self.block("minecraft:stone_bricks")?.default,
            stripe: self.block("minecraft:white_concrete")?.default,
            spawn: self.block("minecraft:orange_concrete")?.default,
        })
    }
}

impl Registries {
    pub fn load() -> io::Result<Self> {
        Self::decode(BYTES, SHA256.trim())
    }

    fn decode(bytes: &[u8], digest: &str) -> io::Result<Self> {
        if sha256(bytes) != digest {
            return Err(invalid("не совпала контрольная сумма SHA-256"));
        }
        let data: Snapshot = serde_json::from_slice(bytes).map_err(invalid)?;
        data.validate()?;
        let world = data.flat_world()?;
        Ok(Self { data, world })
    }

    /// Ordered Registry Data and Update Tags share one immutable snapshot.
    pub fn synchronized(&self) -> &[Registry] {
        &self.data.synchronized
    }

    pub fn tag_groups(&self) -> &[TagGroup] {
        &self.data.tags
    }

    pub fn blocks(&self) -> &[Block] {
        &self.data.blocks
    }

    pub fn dimension(&self) -> &Dimension {
        &self.data.dimensions[usize::from(self.world.dimension.0)]
    }

    pub fn flat(&self) -> &FlatWorld {
        &self.world
    }

    pub fn report(&self) {
        println!("{self}");
        let d = self.dimension();
        let w = &self.world;
        println!(
            "{} · ID {} · min_y {} · высота {} · секций {} · minecraft:plains ID {}",
            d.key,
            w.dimension.0,
            d.min_y,
            d.height,
            d.height / 16,
            w.biome.0
        );
        println!(
            "Состояния блоков · воздух {} · основание {} · трава {} · дорожка {} · полоса {} · центр {}",
            w.air.0, w.foundation.0, w.surface.0, w.path.0, w.stripe.0, w.spawn.0
        );
    }
}

impl fmt::Display for Registries {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = &self.data;
        let tags: usize = self.tag_groups().iter().map(|g| g.tags.len()).sum();
        write!(
            f,
            "Minecraft {} ({}) · реестров {} · блоков {} · тегов {}",
            d.version,
            d.protocol,
            self.synchronized().len(),
            self.blocks().len(),
            tags
        )
    }
}
