//! Reproduce the checked-in snapshot. Never run as part of a build or server startup.
#[path = "../../src/registry/schema.rs"]
mod schema;
mod tags;

use minerust_protocol::{GAME_VERSION, PROTOCOL_VERSION};
use schema::{
    BLOCK_COUNT, Block, BlockId, Dimension, Registry, STATE_COUNT, SYNC, Snapshot, StateId, sha256,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, env, error::Error, fs, io, path::Path, time::Duration};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Inputs = BTreeMap<String, Value>;

#[derive(Deserialize)]
struct Source {
    url: String,
    sha256: String,
}

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data/1.21.1");

// A verified cache makes repeated checks independent of GitHub availability.
async fn load_inputs(offline: bool) -> Result<Inputs> {
    let sources: BTreeMap<String, Source> =
        serde_json::from_slice(&fs::read(Path::new(DATA).join("sources.json"))?)?;
    let cache = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/registry-767");
    fs::create_dir_all(&cache)?;
    let http = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(45))
        .build()?;
    let mut inputs = BTreeMap::new();
    for (name, source) in sources {
        let path = cache.join(&name);
        let cached = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !offline => None,
            Err(e) => return Err(format!("{}: {e}", path.display()).into()),
        };
        let bytes = if let Some(bytes) = cached {
            bytes
        } else {
            let response = http.get(&source.url).send().await?.error_for_status()?;
            response.bytes().await?.to_vec()
        };
        if sha256(&bytes) != source.sha256 {
            return Err(format!("SHA-256 mismatch for {name}").into());
        }
        if !path.exists() {
            fs::write(&path, &bytes)?;
        }
        inputs.insert(name, serde_json::from_slice(&bytes)?);
    }
    Ok(inputs)
}

fn blocks(inputs: &Inputs) -> Result<Vec<Block>> {
    let ids = &inputs["registries.json"]["minecraft:block"]["entries"];
    let report = &inputs["report-blocks.json"];
    let source = inputs["blocks.json"].as_array().ok_or("missing blocks")?;
    let mut blocks = Vec::new();
    let mut next = 0;
    for (id, row) in source.iter().enumerate() {
        let key = format!("minecraft:{}", row["name"].as_str().ok_or("block name")?);
        let states = report[&key]["states"].as_array().ok_or("block states")?;
        let first = next;
        let mut defaults = Vec::new();
        for state in states {
            if state["id"] != next {
                return Err(format!("non-contiguous states for {key}").into());
            }
            if state["default"] == true {
                defaults.push(next);
            }
            next += 1;
        }
        let [default] = defaults[..] else {
            return Err(format!("expected one default for {key}").into());
        };
        if row["id"] != id
            || ids[&key]["protocol_id"] != id
            || row["minStateId"] != first
            || row["maxStateId"] != next - 1
            || row["defaultState"] != default
        {
            return Err(format!("block sources disagree on {key}").into());
        }
        blocks.push(Block {
            id: BlockId(id.try_into()?),
            key,
            first: StateId(first),
            default: StateId(default),
            last: StateId(next - 1),
        });
    }
    if blocks.len() != BLOCK_COUNT
        || u32::from(next) != STATE_COUNT
        || ids.as_object().map(|m| m.len()) != Some(blocks.len())
        || report.as_object().map(|m| m.len()) != Some(blocks.len())
    {
        return Err("wrong block table for protocol 767".into());
    }
    Ok(blocks)
}

fn project(inputs: &Inputs) -> Result<Snapshot> {
    let meta = &inputs["meta.json"];
    let version = &inputs["version.json"];
    if version["minecraftVersion"] != GAME_VERSION
        || meta["id"] != GAME_VERSION
        || version["version"] != PROTOCOL_VERSION
        || meta["protocol_version"] != PROTOCOL_VERSION
        || meta["data_version"] != 3955
    {
        return Err("expected Java 1.21.1 data version 3955, protocol 767".into());
    }

    let codec = &inputs["loginPacket.json"]["dimensionCodec"];
    if codec.as_object().map(|m| m.len()) != Some(SYNC.len()) {
        return Err("unexpected synchronized registries".into());
    }
    let mut synchronized = Vec::new();
    let mut dimensions = Vec::new();
    for (key, size) in SYNC {
        let entries = codec[key]["entries"].as_array().ok_or("registry entries")?;
        if codec[key]["id"] != key || entries.len() != size {
            return Err(format!("unexpected registry {key}").into());
        }
        let mut keys = Vec::new();
        for entry in entries {
            let name = entry["key"].as_str().ok_or("entry key")?;
            if key == "minecraft:dimension_type" {
                let props = &entry["value"]["value"];
                dimensions.push(Dimension {
                    key: name.to_owned(),
                    min_y: serde_json::from_value(props["min_y"]["value"].clone())?,
                    height: serde_json::from_value(props["height"]["value"].clone())?,
                    skylight: props["has_skylight"]["value"] == 1,
                });
            }
            keys.push(name.to_owned());
        }
        synchronized.push(Registry {
            key: key.to_owned(),
            entries: keys,
        });
    }
    let tags = tags::resolve(inputs, &synchronized)?;
    Ok(Snapshot {
        version: GAME_VERSION.to_owned(),
        protocol: PROTOCOL_VERSION,
        synchronized,
        dimensions,
        blocks: blocks(inputs)?,
        tags,
    })
}

// Keep one row per block or tag in the diff. JSON escaping stays with Serde.
fn rows<T: Serialize>(values: &[T]) -> serde_json::Result<String> {
    let rows = values
        .iter()
        .map(serde_json::to_string)
        .collect::<serde_json::Result<Vec<_>>>()?;
    Ok(format!("[\n    {}\n  ]", rows.join(",\n    ")))
}

fn encode(data: &Snapshot) -> Result<String> {
    let mut groups = Vec::new();
    for group in &data.tags {
        groups.push(format!(
            r#"{{"registry":{},"registry_size":{},"tags":{}}}"#,
            serde_json::to_string(&group.registry)?,
            group.registry_size,
            rows(&group.tags)?
        ));
    }
    let json = format!(
        r#"{{
  "version":{},
  "protocol":{},
  "synchronized":{},
  "dimensions":{},
  "blocks":{},
  "tags":[
    {}
  ]
}}
"#,
        serde_json::to_string(&data.version)?,
        data.protocol,
        rows(&data.synchronized)?,
        rows(&data.dimensions)?,
        rows(&data.blocks)?,
        groups.join(",\n    ")
    );
    let _: Snapshot = serde_json::from_str(&json)?;
    Ok(json)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let (mut write, mut offline) = (false, false);
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--write" => write = true,
            "--offline" => offline = true,
            _ => return Err("usage: registry_767 [--offline] [--write]".into()),
        }
    }
    let inputs = load_inputs(offline).await?;
    let json = encode(&project(&inputs)?)?;
    let digest = format!("{}\n", sha256(json.as_bytes()));
    let data = Path::new(DATA).join("registries.json");
    let hash = Path::new(DATA).join("registries.sha256");
    if write {
        fs::write(&data, &json)?;
        fs::write(&hash, &digest)?;
    }
    if fs::read_to_string(data)? != json || fs::read_to_string(hash)? != digest {
        return Err("snapshot differs from pinned inputs".into());
    }
    println!(
        "Verified {} sources · {GAME_VERSION} · SHA-256 {}",
        inputs.len(),
        digest.trim()
    );
    Ok(())
}
