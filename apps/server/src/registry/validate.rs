use super::{
    BIOMES, BLOCKS, DIMENSIONS, invalid,
    schema::{BLOCK_COUNT, STATE_COUNT, SYNC, Snapshot},
};
use minerust_protocol::{GAME_VERSION, PROTOCOL_VERSION};
use std::{collections::HashSet, io};

fn keys<'a>(group: &str, values: impl Iterator<Item = &'a str>) -> io::Result<()> {
    let mut seen = HashSet::new();
    for key in values {
        let valid = key.strip_prefix("minecraft:").is_some_and(|path| {
            !path.is_empty()
                && path
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"/._-".contains(&c))
        });
        if !valid || !seen.insert(key) {
            return Err(invalid(format!(
                "{group} · неверный или повторный ключ {key}"
            )));
        }
    }
    Ok(())
}

impl Snapshot {
    pub(super) fn validate(&self) -> io::Result<()> {
        if self.version != GAME_VERSION || self.protocol != PROTOCOL_VERSION {
            return Err(invalid("версия данных не совпадает с версией протокола"));
        }
        if self.synchronized.len() != SYNC.len() {
            return Err(invalid("неполный набор реестров"));
        }
        for (registry, (key, size)) in self.synchronized.iter().zip(SYNC) {
            if registry.key != key || registry.entries.len() != size {
                return Err(invalid(format!("{key} · неверный порядок или размер")));
            }
            keys(key, registry.entries.iter().map(String::as_str))?;
        }
        let names = &self.registry(DIMENSIONS)?.entries;
        if names.len() != self.dimensions.len() {
            return Err(invalid("неполный список типов измерений"));
        }
        for (key, d) in names.iter().zip(&self.dimensions) {
            if *key != d.key || d.height == 0 || d.height % 16 != 0 || d.min_y % 16 != 0 {
                return Err(invalid(format!("неверное измерение {key}")));
            }
        }
        self.validate_blocks()?;
        self.validate_tags()
    }

    fn validate_blocks(&self) -> io::Result<()> {
        keys(BLOCKS, self.blocks.iter().map(|b| b.key.as_str()))?;
        let mut next = 0;
        for (id, block) in self.blocks.iter().enumerate() {
            if usize::from(block.id.0) != id
                || u32::from(block.first.0) != next
                || !(block.first.0..=block.last.0).contains(&block.default.0)
            {
                return Err(invalid(format!(
                    "неверный ID или диапазон состояний {}",
                    block.key
                )));
            }
            next = u32::from(block.last.0) + 1;
        }
        if self.blocks.len() != BLOCK_COUNT || next != STATE_COUNT {
            return Err(invalid("неполная таблица состояний блоков"));
        }
        Ok(())
    }

    fn validate_tags(&self) -> io::Result<()> {
        keys(
            "теги",
            self.tags.iter().map(|group| group.registry.as_str()),
        )?;
        if self.tags.len() != 13 {
            return Err(invalid("неполный набор групп тегов"));
        }
        for group in &self.tags {
            let key = group.registry.as_str();
            // The tag ID space of a built-in registry is independent of block state IDs.
            let (size, count) = match key {
                BLOCKS => (self.blocks.len(), 184),
                "minecraft:cat_variant" => (11, 2),
                "minecraft:entity_type" => (130, 34),
                "minecraft:fluid" => (5, 2),
                "minecraft:game_event" => (60, 5),
                "minecraft:instrument" => (8, 3),
                "minecraft:item" => (1333, 147),
                "minecraft:point_of_interest_type" => (20, 3),
                "minecraft:banner_pattern" => (self.registry(key)?.entries.len(), 9),
                "minecraft:damage_type" => (self.registry(key)?.entries.len(), 32),
                "minecraft:enchantment" => (self.registry(key)?.entries.len(), 22),
                "minecraft:painting_variant" => (self.registry(key)?.entries.len(), 1),
                BIOMES => (self.registry(key)?.entries.len(), 70),
                _ => return Err(invalid(format!("неизвестная группа тегов {key}"))),
            };
            if group.registry_size != size || group.tags.len() != count {
                return Err(invalid(format!("{key} · размер реестра или число тегов")));
            }
            keys(key, group.tags.iter().map(|t| t.key.as_str()))?;
            for tag in &group.tags {
                let mut unique = HashSet::new();
                if tag
                    .ids
                    .iter()
                    .any(|id| usize::from(*id) >= size || !unique.insert(*id))
                {
                    return Err(invalid(format!(
                        "{key} · неверный или повторный ID в {}",
                        tag.key
                    )));
                }
            }
        }
        Ok(())
    }
}
