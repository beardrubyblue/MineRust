//! Passive discovery only. Never run executables while scanning the system.
//! The existing Java probe still runs before downloading or launching the game.
mod inventory;
pub use inventory::{Origin, Runtime, Search, display_path};
use std::path::{Path, PathBuf};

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

fn allowed(path: &Path) -> bool {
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
                || matches!(
                    name.as_str(),
                    ".minecraft"
                        | "minecraft"
                        | "minerust"
                        | "prism"
                        | "multimc"
                        | "polymc"
                        | "curseforge"
                        | "modrinthapp"
                        | "atlauncher"
                        | ".lunarclient"
                        | ".feather"
                        | ".tlauncher"
                        | ".technic"
                )
        })
}

fn architecture(path: &Path) -> Option<&'static str> {
    use std::io::{Read, Seek, SeekFrom};
    // Mojang's jlink runtime omits OS_ARCH in its release file. Inspect the
    // Windows PE machine field without starting anything discovered on PATH.
    let mut file = std::fs::File::open(path).ok()?;
    let mut dos = [0; 64];
    if file.read_exact(&mut dos).is_err() || &dos[..2] != b"MZ" {
        return None;
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    let mut header = [0; 6];
    file.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    file.read_exact(&mut header).ok()?;
    match &header {
        b"PE\0\0\x64\x86" => Some("x64"),
        b"PE\0\0\x4c\x01" => Some("x86"),
        b"PE\0\0\x64\xaa" => Some("ARM64"),
        _ => None,
    }
}

#[cfg(not(windows))]
fn candidates() -> Vec<PathBuf> {
    Vec::new()
}

fn system_runtimes(paths: impl IntoIterator<Item = PathBuf>) -> impl Iterator<Item = Runtime> {
    let mut seen = std::collections::HashSet::new();
    paths.into_iter().filter_map(move |path| {
        if !allowed(&path) || !path.is_file() {
            return None;
        }
        let exe = path.canonicalize().ok()?;
        if !allowed(&exe) || !seen.insert(exe.clone()) {
            return None;
        }
        Runtime::read(exe, Origin::System)
    })
}

#[cfg(any(windows, test))]
pub(crate) fn select(paths: impl IntoIterator<Item = PathBuf>, expected: u32) -> Discovery {
    let mut result = Discovery::default();
    for runtime in system_runtimes(paths).filter(|r| r.arch == "x64") {
        if runtime.major == expected {
            result.selected = Some((runtime.exe, runtime.version));
            break;
        }
        if !result.other.contains(&runtime.major) {
            result.other.push(runtime.major);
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
        let scan = Search::default();
        scan.walk(vec![temp.path().into()], Origin::External, &[]);
        let rows = scan.drain();
        assert_eq!(rows.len(), 4);
        let parallel = Search::default();
        parallel.parallel(vec![temp.path().into()], &[]);
        let paths = |values: &[Runtime]| {
            values
                .iter()
                .map(|r| r.exe.clone())
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(paths(&rows), paths(&parallel.drain()));
        assert_eq!(scan.count(), parallel.count());
        // Simulate a manual scan that checked this launcher first. The second
        // pass must keep searching other directories without revisiting it.
        let first = temp.path().join("PrismLauncher");
        let ordered = Search::default();
        ordered.walk(vec![first.clone()], Origin::External, &[]);
        ordered.parallel(vec![temp.path().into()], &[first]);
        let all = ordered.drain();
        assert_eq!(paths(&rows), paths(&all));
        assert_eq!(rows.len(), all.len());
        assert_eq!(scan.count(), ordered.count());
        let prism = rows
            .iter()
            .find(|r| r.path().contains("PrismLauncher"))
            .unwrap();
        assert!(prism.compatible(Some(21)));
        assert!(!prism.compatible(Some(17)));
        assert_eq!(prism.origin, Origin::External);
        assert!(select([prism.exe.clone()], 21).selected.is_none());
        let stopped = Search::default();
        stopped.cancel();
        stopped.parallel(vec![temp.path().into()], &[]);
        assert_eq!(stopped.count(), 0);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Read-only scan of local drives. Never executes detected programs."]
    fn scan_local_disks() {
        let dir = tempfile::tempdir().unwrap();
        let scan = Search::default();
        let start = std::time::Instant::now();
        let mut rows = vec![];
        std::thread::scope(|s| {
            let task = s.spawn(|| scan.run(dir.path(), true, vec![]));
            while !task.is_finished() {
                let batch = scan.drain();
                if rows.is_empty() && !batch.is_empty() {
                    eprintln!("First result available at {:?}", start.elapsed());
                }
                rows.extend(batch);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        rows.extend(scan.drain());
        eprintln!("Full disk scan in {:?}", start.elapsed());
        let prism = rows
            .iter()
            .filter(|r| r.path().to_ascii_lowercase().contains("prismlauncher"))
            .collect::<Vec<_>>();
        assert!(
            prism
                .iter()
                .all(|r| r.origin == Origin::External && !allowed(&r.exe))
        );
        eprintln!(
            "{} folders, {} Java entries, {} Prism, {} compatible Prism",
            scan.count(),
            rows.len(),
            prism.len(),
            prism.iter().filter(|r| r.compatible(Some(21))).count()
        );
        assert!(scan.count() > 0);
    }
}
