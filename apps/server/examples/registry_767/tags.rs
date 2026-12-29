use super::{
    Inputs, Registry, Result,
    schema::{Tag, TagGroup},
};
use std::collections::{BTreeMap, HashSet};

type Entries = BTreeMap<String, u16>;
type Definitions = BTreeMap<String, Vec<String>>;

fn ids(inputs: &Inputs, registries: &[Registry], key: &str) -> Result<Entries> {
    let mut ids = Entries::new();
    if let Some(registry) = registries.iter().find(|r| r.key == key) {
        for (index, entry) in registry.entries.iter().enumerate() {
            if ids.insert(entry.clone(), index.try_into()?).is_some() {
                return Err(format!("duplicate entry in {key}").into());
            }
        }
    } else {
        let entries = inputs["registries.json"][key]["entries"]
            .as_object()
            .ok_or("missing built-in registry")?;
        for (name, entry) in entries {
            ids.insert(
                name.clone(),
                serde_json::from_value(entry["protocol_id"].clone())?,
            );
        }
        let mut values: Vec<_> = ids.values().copied().collect();
        values.sort_unstable();
        if !values.into_iter().eq(0..u16::try_from(entries.len())?) {
            return Err(format!("invalid built-in registry IDs in {key}").into());
        }
    }
    Ok(ids)
}

// Expand nested tags in declaration order. The first occurrence of an ID wins.
fn expand<'a>(
    key: &'a str,
    definitions: &'a Definitions,
    ids: &Entries,
    stack: &mut Vec<&'a str>,
    resolved: &mut BTreeMap<String, Vec<u16>>,
) -> Result<Vec<u16>> {
    if let Some(value) = resolved.get(key) {
        return Ok(value.clone());
    }
    if stack.contains(&key) {
        return Err(format!("tag cycle at {key}").into());
    }
    stack.push(key);
    let mut values = Vec::new();
    for entry in definitions
        .get(key)
        .ok_or_else(|| format!("unknown tag {key}"))?
    {
        if let Some(reference) = entry.strip_prefix('#') {
            values.extend(expand(reference, definitions, ids, stack, resolved)?);
        } else {
            values.push(
                *ids.get(entry)
                    .ok_or_else(|| format!("unknown entry {entry} in {key}"))?,
            );
        }
    }
    stack.pop();
    let mut seen = HashSet::new();
    values.retain(|id| seen.insert(*id));
    resolved.insert(key.to_owned(), values.clone());
    Ok(values)
}

pub fn resolve(inputs: &Inputs, registries: &[Registry]) -> Result<Vec<TagGroup>> {
    let mut groups = Vec::new();
    for (name, data) in inputs {
        let Some(kind) = name
            .strip_prefix("tags-")
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        let registry = format!("minecraft:{}", kind.replace("worldgen-", "worldgen/"));
        let ids = ids(inputs, registries, &registry)?;
        let mut definitions = Definitions::new();
        for (key, value) in data.as_object().ok_or("tag definitions")? {
            definitions.insert(
                format!("minecraft:{key}"),
                serde_json::from_value(value["values"].clone())?,
            );
        }
        let mut resolved = BTreeMap::new();
        let mut tags = Vec::new();
        for key in definitions.keys() {
            tags.push(Tag {
                key: key.clone(),
                ids: expand(key, &definitions, &ids, &mut Vec::new(), &mut resolved)?,
            });
        }
        groups.push(TagGroup {
            registry,
            registry_size: ids.len(),
            tags,
        });
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_tags_keep_first_occurrence_and_reject_bad_links() {
        let ids = Entries::from([("a".into(), 1), ("b".into(), 2)]);
        let definitions = Definitions::from([
            ("one".into(), vec!["a".into(), "b".into()]),
            ("two".into(), vec!["b".into(), "#one".into()]),
            ("loop".into(), vec!["#cycle".into()]),
            ("cycle".into(), vec!["#loop".into()]),
            ("broken".into(), vec!["unknown".into()]),
        ]);
        let lookup = |name| expand(name, &definitions, &ids, &mut vec![], &mut BTreeMap::new());
        assert_eq!(lookup("two").unwrap(), [2, 1]);
        for bad in ["loop", "broken", "missing"] {
            assert!(lookup(bad).is_err());
        }
    }
}
