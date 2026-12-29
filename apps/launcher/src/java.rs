//! Passive discovery only. Never run executables while scanning the system.
//! The existing Java probe still runs before downloading or launching the game.
use std::path::PathBuf;

#[derive(Debug)]
pub enum Source {
    Manual,
    System(String),
    Managed { present: bool, other: Vec<u32> },
}

#[derive(Default)]
pub struct Discovery {
    pub selected: Option<(PathBuf, String)>,
    pub other: Vec<u32>,
}

#[cfg(windows)]
pub async fn discover(major: u32) -> Discovery {
    tokio::task::spawn_blocking(move || select(candidates(), major))
        .await
        .unwrap_or_default()
}

#[cfg(not(windows))]
pub async fn discover(_: u32) -> Discovery {
    Discovery::default()
}

#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    use std::{env, fs};
    let mut list = Vec::new();
    for var in ["JAVA_HOME", "JDK_HOME", "JRE_HOME"] {
        if let Some(home) = env::var_os(var) {
            list.push(PathBuf::from(home).join("bin/java.exe"));
        }
    }
    if let Some(path) = env::var_os("PATH") {
        list.extend(env::split_paths(&path).map(|p| p.join("java.exe")));
    }
    for hive in [
        windows_registry::LOCAL_MACHINE,
        windows_registry::CURRENT_USER,
    ] {
        for family in [
            "JDK",
            "JRE",
            "Java Development Kit",
            "Java Runtime Environment",
        ] {
            let Ok(key) = hive.open(format!(r"SOFTWARE\JavaSoft\{family}")) else {
                continue;
            };
            let Ok(names) = key.keys() else { continue };
            for name in names.take(64) {
                if let Ok(home) = key.open(name).and_then(|k| k.get_string("JavaHome")) {
                    list.push(PathBuf::from(home).join("bin/java.exe"));
                }
            }
        }
    }
    let system = env::var_os("ProgramFiles").map(PathBuf::from);
    let user = env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs"));
    for base in [system, user].into_iter().flatten() {
        for vendor in [
            "Java",
            "Eclipse Adoptium",
            "Microsoft",
            "Amazon Corretto",
            "Zulu",
            "BellSoft",
            "Semeru",
            "AdoptOpenJDK",
        ] {
            let Ok(entries) = fs::read_dir(base.join(vendor)) else {
                continue;
            };
            list.extend(
                entries
                    .flatten()
                    .take(128)
                    .map(|dir| dir.path().join("bin/java.exe")),
            );
        }
    }
    list
}

#[cfg(any(windows, test))]
fn allowed(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return false;
        }
    }
    path.is_absolute()
        && !path.components().any(|part| {
            let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            name.contains("launcher")
                || matches!(name.as_str(), ".minecraft" | "minerust" | "prism")
        })
}

#[cfg(any(windows, test))]
fn x64_image(path: &std::path::Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    // Mojang's jlink runtime omits OS_ARCH in its release file. Inspect the
    // Windows PE machine field without starting anything discovered on PATH.
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut dos = [0; 64];
    if file.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" {
        return false;
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    let mut header = [0; 6];
    file.seek(SeekFrom::Start(u64::from(offset))).is_ok()
        && file.read_exact(&mut header).is_ok()
        && &header == b"PE\0\0\x64\x86"
}

#[cfg(any(windows, test))]
pub(crate) fn select(paths: impl IntoIterator<Item = PathBuf>, expected: u32) -> Discovery {
    use std::fs;
    let mut result = Discovery::default();
    let mut seen = std::collections::HashSet::new();
    for path in paths {
        if !allowed(&path) || !path.is_file() {
            continue;
        }
        let Ok(exe) = path.canonicalize() else {
            continue;
        };
        if !allowed(&exe) || !seen.insert(exe.clone()) {
            continue;
        }
        let Some(home) = exe.parent().and_then(|dir| dir.parent()) else {
            continue;
        };
        if !x64_image(&exe)
            || !x64_image(&home.join("bin/server/jvm.dll"))
            || !home.join("lib/modules").is_file()
        {
            continue;
        }
        let release = home.join("release");
        if !fs::metadata(&release).is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024) {
            continue;
        }
        let Ok(data) = fs::read_to_string(release) else {
            continue;
        };
        let prop = |key: &str| {
            data.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(k, _)| k.trim() == key)
                .map(|(_, v)| v.trim().trim_matches('"'))
        };
        if !matches!(prop("OS_ARCH"), None | Some("amd64" | "x86_64" | "x64")) {
            continue;
        }
        let Some(version) = prop("JAVA_VERSION").filter(|s| {
            s.len() <= 48
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
        }) else {
            continue;
        };
        let Some(major) = version
            .split(['.', '-', '+'])
            .next()
            .and_then(|v| v.parse::<u32>().ok())
        else {
            continue;
        };
        if major == expected {
            result.selected = Some((exe, version.to_owned()));
            break;
        }
        if !result.other.contains(&major) {
            result.other.push(major);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn exact_x64_only_skips_other_launchers_incomplete_and_duplicate_homes() {
        let temp = tempfile::tempdir().unwrap();
        let java = |name: &str, version: &str, arch: &str| {
            let root = temp.path().join(name);
            fs::create_dir_all(root.join("bin/server")).unwrap();
            fs::create_dir_all(root.join("lib")).unwrap();
            fs::write(
                root.join("release"),
                format!("JAVA_VERSION=\"{version}\"\nOS_ARCH=\"{arch}\"\n"),
            )
            .unwrap();
            let mut image = vec![0; 64];
            image[..2].copy_from_slice(b"MZ");
            image[60] = 64;
            image.extend_from_slice(b"PE\0\0\x64\x86");
            fs::write(root.join("bin/server/jvm.dll"), &image).unwrap();
            fs::write(root.join("lib/modules"), b"test").unwrap();
            let exe = root.join("bin/java.exe");
            fs::write(&exe, &image).unwrap();
            exe
        };
        let wrong = java("JDK 17", "17.0.14", "amd64");
        let mut paths = vec![
            wrong.clone(),
            wrong,
            java("PrismLauncher", "21.0.1", "amd64"),
            java("MineRust", "21.0.1", "amd64"),
            java("arm", "21.0.1", "aarch64"),
            java("32", "21.0.1", "x86"),
            java("old", "bad", "amd64"),
        ];
        let broken = java("broken", "21.0.1", "amd64");
        fs::remove_file(temp.path().join("broken/bin/server/jvm.dll")).unwrap();
        paths.push(broken);
        let invalid = java("bad-arch", "21.0.1", "amd64");
        fs::write(&invalid, b"not a PE file").unwrap();
        paths.push(invalid);
        assert!(select(paths.clone(), 17).selected.is_some());
        let missing = select(paths.clone(), 21);
        assert!(missing.selected.is_none());
        assert_eq!(missing.other, vec![17]);
        let good = java("Новая Java", "21.0.13", "x86_64");
        fs::write(
            temp.path().join("Новая Java/release"),
            "JAVA_VERSION=\"21.0.13\"\n",
        )
        .unwrap();
        paths.push(good.clone());
        assert_eq!(
            select(paths, 21).selected,
            Some((good.canonicalize().unwrap(), "21.0.13".into()))
        );
        assert!(!allowed(std::path::Path::new("bin/java.exe")));
    }
}
