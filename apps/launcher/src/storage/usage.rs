//! Logical file sizes inside MineRust. Never inspect a world's contents or
//! include file, world, player or directory names in a diagnostic report.
use super::{disk_space, folder, linked};
use crate::{catalog::supported_id, download::format_size};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Default, Debug, Clone, Copy)]
pub struct Usage {
    clients: u64,
    worlds: u64,
    game: u64,
    java: u64,
    cache: u64,
    parts: u64,
    other: u64,
    pub free: Option<u64>,
    pub incomplete: bool,
}

#[derive(Clone, Copy)]
enum Area {
    Root,
    Versions,
    Release,
    Game,
    Saves,
    PlayerFiles,
    Cache,
    SharedFiles,
    Parts,
    Java,
    Other,
}

impl Area {
    fn child(self, path: &Path) -> Option<Self> {
        use Area::*;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        match (self, name) {
            (Root, "versions") => Some(Versions),
            (Root, "cache") => Some(Cache),
            (Root, "runtime") => Some(Java),
            (Root, "updates" | "logs") => Some(Other),
            (Versions, id) if supported_id(id) => Some(Release),
            (Release, "game") => Some(Game),
            (Release, "natives") => Some(Other),
            (Root | Versions | Release, _) => None,
            (Game, "saves") => Some(Saves),
            (Game, _) => Some(PlayerFiles),
            (Cache, "partials") => Some(Parts),
            (Cache, _) => Some(SharedFiles),
            _ => Some(self),
        }
    }
}

impl Usage {
    fn add(&mut self, area: Area, path: &Path, bytes: u64) {
        use Area::*;
        let counter = match area {
            Release if path.file_name().is_some_and(|s| s == "client.jar") => &mut self.clients,
            Game | PlayerFiles => &mut self.game,
            Saves => &mut self.worlds,
            Java => &mut self.java,
            Cache | SharedFiles => &mut self.cache,
            Parts => &mut self.parts,
            _ => &mut self.other,
        };
        *counter = counter.saturating_add(bytes);
    }

    pub fn read(root: &Path) -> Self {
        let mut usage = Self::default();
        match folder(root, false) {
            Err(_) => {
                usage.incomplete = true;
                return usage;
            }
            Ok(exists) => {
                usage.free = disk_space(root).ok().map(|s| s.available_space());
                if !exists {
                    return usage;
                }
            }
        }
        // Keep a very large saves folder from tying up a background worker.
        let start = Instant::now();
        let mut pending = vec![(root.to_path_buf(), Area::Root)];
        while let Some((dir, area)) = pending.pop() {
            let Ok(entries) = fs::read_dir(dir) else {
                usage.incomplete = true;
                continue;
            };
            for entry in entries {
                if start.elapsed() > Duration::from_secs(5) {
                    usage.incomplete = true;
                    return usage;
                }
                let Ok(entry) = entry else {
                    usage.incomplete = true;
                    continue;
                };
                // DirEntry::metadata does not follow symbolic links.
                let Ok(meta) = entry.metadata() else {
                    usage.incomplete = true;
                    continue;
                };
                if linked(&meta) {
                    continue;
                }
                let path = entry.path();
                if meta.is_dir() {
                    if let Some(child) = area.child(&path) {
                        pending.push((path, child));
                    }
                } else if meta.is_file() {
                    usage.add(area, &path, meta.len());
                }
            }
        }
        usage
    }

    fn total(&self) -> u64 {
        [
            self.clients,
            self.worlds,
            self.game,
            self.java,
            self.cache,
            self.parts,
            self.other,
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    pub fn summary(&self) -> String {
        let total = if self.incomplete {
            "подсчёт неполный".into()
        } else {
            format_size(self.total())
        };
        let free = self.free.map_or_else(|| "неизвестно".into(), format_size);
        format!(
            "MineRust {total}  ·  Миры {}  ·  Кэш {}  ·  Java {}  ·  Свободно {free}",
            format_size(self.worlds),
            format_size(self.cache),
            format_size(self.java)
        )
    }

    pub fn details(&self) -> String {
        format!(
            "{}\nКлиенты {}  ·  Прочие данные игр {}  ·  Части загрузок {}  ·  Остальное {}",
            self.summary(),
            format_size(self.clients),
            format_size(self.game),
            format_size(self.parts),
            format_size(self.other)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_managed_trees_and_keeps_orphaned_saves_private() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("MineRust");
        assert_eq!(Usage::read(&root).total(), 0);
        assert!(!root.exists());
        for (path, len) in [
            ("versions/1.21.1/client.jar", 10),
            ("versions/1.21.1/game/screenshots/one.png", 4),
            ("versions/1.20.1/game/saves/private-name/level.dat", 14),
            ("versions/Modded/game/saves/level.dat", 1024),
            ("cache/assets/objects/a", 11),
            ("cache/partials/tmp", 3),
            ("runtime/java/bin/java.exe", 7),
            ("updates/launcher-x64.pending", 5),
            ("PrismLauncher/other/file", 1024),
        ] {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, vec![1; len]).unwrap();
        }
        let usage = Usage::read(&root);
        assert_eq!((usage.clients, usage.worlds, usage.game), (10, 14, 4));
        assert_eq!((usage.cache, usage.parts, usage.java), (11, 3, 7));
        assert_eq!(usage.total(), 54);
        assert!(!usage.incomplete);
        assert!(!usage.details().contains("private-name"));
        assert!(!usage.details().contains(&root.to_string_lossy()[..]));
        assert!(
            root.join("versions/1.20.1/game/saves/private-name/level.dat")
                .is_file()
        );
    }

    #[test]
    fn skips_links_to_directories_outside_the_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("MineRust");
        fs::create_dir(&root).unwrap();
        fs::write(tmp.path().join("outside"), b"outside").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path(), root.join("cache")).unwrap();
        #[cfg(windows)]
        if std::os::windows::fs::symlink_dir(tmp.path(), root.join("cache")).is_err() {
            return; // Windows may require Developer Mode for symlinks.
        }
        assert_eq!(Usage::read(&root).total(), 0);
    }
}
