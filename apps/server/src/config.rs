use serde::Deserialize;
use std::{fs, io, path::Path};
use uuid::Uuid;

pub const PATH: &str = ".minerust/server.local.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default)]
    allowed_uuids: Vec<Uuid>,
}

pub fn load(path: &Path) -> io::Result<Vec<Uuid>> {
    match fs::read_to_string(path) {
        Ok(source) => parse(&source),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn parse(source: &str) -> io::Result<Vec<Uuid>> {
    let bad_config = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Проверьте .minerust/server.local.toml и список allowed_uuids",
        )
    };
    let settings: Settings = toml::from_str(source).map_err(|_| bad_config())?;
    if settings.allowed_uuids.iter().any(Uuid::is_nil) {
        return Err(bad_config());
    }
    Ok(settings.allowed_uuids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_non_nil_uuids_enable_login() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("allowed_uuids = []").unwrap().is_empty());
        assert!(parse("online_mode = false").is_err());
        assert!(parse("allowed_uuids = ['Test_1']").is_err());
        assert!(parse("allowed_uuids = ['00000000-0000-0000-0000-000000000000']").is_err());
        let list = parse("allowed_uuids = ['00010203-0405-0607-0809-0a0b0c0d0e0f']").unwrap();
        assert_eq!(
            list,
            [Uuid::from_u128(0x00010203_0405_0607_0809_0a0b0c0d0e0f)]
        );
    }
}
