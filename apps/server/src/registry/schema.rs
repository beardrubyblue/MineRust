//! Offline projection of protocol metadata. Shared with the regeneration tool.
use serde::{Deserialize, Serialize};

pub const BLOCK_COUNT: usize = 1060;
pub const STATE_COUNT: u32 = 26684;

// Configuration order observed in the 1.21.1 login capture.
pub const SYNC: [(&str, usize); 11] = [
    ("minecraft:worldgen/biome", 64),
    ("minecraft:chat_type", 7),
    ("minecraft:trim_pattern", 18),
    ("minecraft:trim_material", 10),
    ("minecraft:wolf_variant", 9),
    ("minecraft:painting_variant", 50),
    ("minecraft:dimension_type", 4),
    ("minecraft:damage_type", 47),
    ("minecraft:banner_pattern", 43),
    ("minecraft:enchantment", 42),
    ("minecraft:jukebox_song", 19),
];

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub version: String,
    pub protocol: i32,
    pub synchronized: Vec<Registry>,
    pub dimensions: Vec<Dimension>,
    pub blocks: Vec<Block>,
    pub tags: Vec<TagGroup>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub key: String,
    // The position in this array is the wire ID. Never sort these keys.
    pub entries: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub key: String,
    pub min_y: i16,
    pub height: u16,
    pub skylight: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BlockId(pub u16);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StateId(pub u16);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub id: BlockId,
    pub key: String,
    pub first: StateId,
    pub default: StateId,
    pub last: StateId,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagGroup {
    pub registry: String,
    // Built-in registries such as items are not sent in Registry Data.
    pub registry_size: usize,
    pub tags: Vec<Tag>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub key: String,
    pub ids: Vec<u16>,
}

pub fn sha256(bytes: &[u8]) -> String {
    openssl::sha::sha256(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
