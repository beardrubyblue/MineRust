use super::{schema::BlockId, *};
use std::io::ErrorKind;

#[test]
fn flat_world_uses_the_same_ids_as_configuration() {
    let registries = Registries::load().unwrap();
    let data = &registries.data;
    let world = &registries.world;
    let d = registries.dimension();
    assert_eq!(world.dimension, DimensionId(0));
    assert_eq!(world.biome, BiomeId(39));
    assert_eq!(
        data.registry(BIOMES).unwrap().entries[39],
        "minecraft:plains"
    );
    assert_eq!(d.key, "minecraft:overworld");
    assert_eq!((d.min_y, d.height / 16, d.skylight), (-64, 24, true));
    assert_eq!(world.air, StateId(0));
    assert_eq!(world.foundation, StateId(1));
    assert_eq!(world.surface, StateId(9));
    assert_eq!(world.path, StateId(6537));
    assert_eq!(world.stripe, StateId(12728));
    assert_eq!(world.spawn, StateId(12729));
    let grass = data.block("minecraft:grass_block").unwrap();
    assert_eq!(grass.id, BlockId(8));
    assert_eq!(grass.default, world.surface);
    assert_eq!(
        data.synchronized
            .iter()
            .map(|r| r.entries.len())
            .sum::<usize>(),
        313
    );
}

#[test]
fn tags_use_their_own_registry_and_expand_nested_references() {
    let data = Registries::load().unwrap().data;
    let oak = data.block("minecraft:oak_door").unwrap();
    assert!(data.tagged(BLOCKS, "minecraft:wooden_doors", oak.id.0));
    assert!(data.tagged(BLOCKS, "minecraft:doors", oak.id.0));
    assert!(!data.tagged(BLOCKS, "minecraft:doors", oak.default.0));
    assert!(data.tagged(BIOMES, "minecraft:is_overworld", 39));
    assert!(!data.tagged(BIOMES, "minecraft:is_nether", 39));
    assert_eq!(data.tags.iter().map(|g| g.tags.len()).sum::<usize>(), 514);
}

#[test]
fn bad_checksum_and_incorrect_entry_order_fail_closed() {
    let mut broken = BYTES.to_vec();
    broken.push(b' ');
    assert!(Registries::decode(&broken, SHA256.trim()).is_err());
    let original = std::str::from_utf8(BYTES).unwrap();
    let swapped = original.replacen(
        r#""minecraft:badlands","minecraft:bamboo_jungle""#,
        r#""minecraft:bamboo_jungle","minecraft:badlands""#,
        1,
    );
    assert_ne!(original, swapped);
    assert!(Registries::decode(swapped.as_bytes(), SHA256.trim()).is_err());
}

// Recompute the file hash so these tests exercise semantic validation as well.
fn rejects(edit: impl FnOnce(&mut Snapshot)) {
    let mut data: Snapshot = serde_json::from_slice(BYTES).unwrap();
    edit(&mut data);
    let bytes = serde_json::to_vec(&data).unwrap();
    let error = Registries::decode(&bytes, &sha256(&bytes))
        .err()
        .expect("invalid snapshot accepted");
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

#[test]
fn wrong_release_missing_keys_and_duplicate_entries_are_rejected() {
    rejects(|d| d.version = "1.21".into()); // Same protocol number, different core pack.
    rejects(|d| d.protocol = 766);
    rejects(|d| d.synchronized.swap(0, 1));
    rejects(|d| d.synchronized[0].entries[39] = "minecraft:unknown".into());
    rejects(|d| d.synchronized[0].entries[39] = "minecraft:badlands".into());
    rejects(|d| d.dimensions.swap(0, 1));
    rejects(|d| d.dimensions[0].height = 256);
    rejects(|d| d.dimensions.clear());
}

#[test]
fn broken_state_ranges_and_missing_platform_blocks_are_rejected() {
    rejects(|d| d.blocks[0].id = BlockId(1));
    rejects(|d| d.blocks[8].default = StateId(10));
    rejects(|d| d.blocks[8].first = StateId(7));
    rejects(|d| d.blocks[8].first = StateId(9));
    rejects(|d| d.blocks[647].key = "minecraft:unknown".into());
}

#[test]
fn tags_reject_duplicates_stale_references_and_wrong_id_spaces() {
    rejects(|d| d.tags.clear());
    rejects(|d| d.tags[0].registry_size += 1);
    rejects(|d| d.tags[0].tags[0].ids = vec![0, 0]);
    rejects(|d| d.tags[0].tags[0].ids = vec![u16::MAX]);
    rejects(|d| {
        let group = d.tags.iter_mut().find(|g| g.registry == BLOCKS).unwrap();
        let tag = group
            .tags
            .iter_mut()
            .find(|t| t.key == "minecraft:dirt")
            .unwrap();
        tag.ids.retain(|id| *id != 8);
    });
}
