use super::{architecture, candidates, system_runtimes};
use crate::storage::linked;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    Managed,
    System,
    External,
}

#[derive(Clone, Debug)]
pub struct Runtime {
    pub exe: PathBuf,
    pub version: String,
    pub major: u32,
    pub arch: &'static str,
    pub origin: Origin,
}

impl Runtime {
    pub(super) fn read(exe: PathBuf, origin: Origin) -> Option<Self> {
        let bin = exe.parent()?;
        let home = bin.parent()?;
        let arch = architecture(&exe)?;
        let jvm = architecture(&bin.join("server/jvm.dll"))
            .or_else(|| architecture(&bin.join("client/jvm.dll")))?;
        if arch != jvm {
            return None;
        }
        let release = home.join("release");
        let meta = fs::symlink_metadata(&release).ok()?;
        const MAX: u64 = 128 * 1024;
        if !meta.is_file() || linked(&meta) || meta.len() > MAX {
            return None;
        }
        let mut data = String::new();
        fs::File::open(release)
            .ok()?
            .take(MAX + 1)
            .read_to_string(&mut data)
            .ok()?;
        if data.len() as u64 > MAX {
            return None;
        }
        let prop = |key: &str| {
            data.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(k, _)| k.trim() == key)
                .map(|(_, v)| v.trim().trim_matches('"'))
        };
        if arch == "x64" && !matches!(prop("OS_ARCH"), None | Some("amd64" | "x86_64" | "x64")) {
            return None;
        }
        let version = prop("JAVA_VERSION").filter(|s| {
            s.len() <= 48
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
        })?;
        let major = version
            .strip_prefix("1.")
            .unwrap_or(version)
            .split(['.', '-', '+', '_'])
            .next()?
            .parse::<u32>()
            .ok()?;
        if major < 1
            || !(if major <= 8 {
                home.join("lib/rt.jar")
            } else {
                home.join("lib/modules")
            })
            .is_file()
        {
            return None;
        }
        Some(Self {
            exe,
            version: version.to_string(),
            major,
            arch,
            origin,
        })
    }

    pub fn path(&self) -> String {
        display_path(&self.exe)
    }

    pub fn compatible(&self, required: Option<u32>) -> bool {
        self.arch == "x64" && self.major >= 17 && required.is_none_or(|v| v == self.major)
    }
}

pub fn display_path(exe: &Path) -> String {
    let path = exe.to_string_lossy();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
}

#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
        System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    };
    // SAFETY: drive roots are NUL-terminated UTF-16. No network volumes.
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|letter| mask & (1 << (letter - b'A')) != 0)
        .filter_map(|letter| {
            let path = format!("{}:\\", letter as char);
            let name = path.encode_utf16().chain([0]).collect::<Vec<_>>();
            matches!(
                unsafe { GetDriveTypeW(name.as_ptr()) },
                DRIVE_FIXED | DRIVE_REMOVABLE
            )
            .then(|| PathBuf::from(path))
        })
        .collect()
}

#[cfg(not(windows))]
fn drives() -> Vec<PathBuf> {
    Vec::new()
}

fn searchable(meta: &fs::Metadata) -> bool {
    if linked(meta) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_OFFLINE;
        if meta.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0 {
            return false;
        }
    }
    true
}

// Only the explicit disk scan may expand these roots. A shortcut to a known
// runtime must respect the same drive, permission and junction boundaries
// as walking into it from the drive root.
fn priority_paths(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (variable, name) in [
        ("APPDATA", "PrismLauncher/java"),
        ("APPDATA", ".minecraft/runtime"),
        ("APPDATA", "ModrinthApp/meta/java_versions"),
        (
            "LOCALAPPDATA",
            "Packages/Microsoft.4297127D64EC6_8wekyb3d8bbwe/LocalCache/Local/runtime",
        ),
        ("USERPROFILE", "curseforge/minecraft/Install/runtime"),
        ("USERPROFILE", ".jdks"),
    ] {
        let Some(base) = std::env::var_os(variable) else {
            continue;
        };
        let path = PathBuf::from(base).join(name);
        if drives.iter().any(|root| path.starts_with(root))
            && path
                .ancestors()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && searchable(&m)))
        {
            paths.push(path);
        }
    }
    paths
}

// The worker owns no UI state. Cancellation also works while a large directory
// is being enumerated. Only runtime metadata, never arbitrary file names, is sent.
#[derive(Default)]
pub struct Search {
    stop: AtomicBool,
    folders: AtomicUsize,
    found: Mutex<Vec<Runtime>>,
}

impl Search {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn count(&self) -> usize {
        self.folders.load(Ordering::Relaxed)
    }
    pub fn drain(&self) -> Vec<Runtime> {
        std::mem::take(&mut *self.found.lock().unwrap())
    }

    pub fn run(&self, root: &Path, full: bool, selected: Vec<PathBuf>) {
        let known: Vec<_> = system_runtimes(candidates()).collect();
        self.found.lock().unwrap().extend(known);
        let managed = root.join("runtime");
        if crate::storage::folder(root, false).unwrap_or(false)
            && crate::storage::folder(&managed, false).unwrap_or(false)
        {
            self.walk(vec![managed.clone()], Origin::Managed, &[]);
        }
        // Recheck previous explicit choices without adding them to auto discovery.
        for path in selected {
            if !path.starts_with(&managed)
                && let Ok(exe) = path.canonicalize()
                && let Some(runtime) = Runtime::read(exe, Origin::External)
            {
                self.found.lock().unwrap().push(runtime);
            }
        }
        if full {
            let roots = drives();
            let mut scanned = priority_paths(&roots);
            self.walk(scanned.clone(), Origin::External, &[]);
            scanned.push(managed);
            self.parallel(roots, &scanned);
        }
    }

    pub(super) fn walk(&self, mut pending: Vec<PathBuf>, origin: Origin, excluded: &[PathBuf]) {
        while let Some(dir) = pending.pop() {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            self.directory(&dir, origin, excluded, |child| pending.push(child));
        }
    }

    // Work stealing keeps all workers busy even on a single large drive.
    // Use a private, bounded pool so disk I/O doesn't starve UI or download work.
    pub(super) fn parallel(&self, roots: Vec<PathBuf>, excluded: &[PathBuf]) {
        let count = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .clamp(2, 10);
        let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(count).build() else {
            return self.walk(roots, Origin::External, excluded);
        };
        pool.scope(|scope| {
            for root in roots {
                scope.spawn(move |s| self.subtree(s, root, excluded));
            }
        });
    }

    fn subtree<'a>(&'a self, scope: &rayon::Scope<'a>, dir: PathBuf, excluded: &'a [PathBuf]) {
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        self.directory(&dir, Origin::External, excluded, |child| {
            scope.spawn(move |s| self.subtree(s, child, excluded));
        });
    }

    fn directory(
        &self,
        dir: &Path,
        origin: Origin,
        excluded: &[PathBuf],
        mut push: impl FnMut(PathBuf),
    ) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        self.folders.fetch_add(1, Ordering::Relaxed);
        for item in entries.flatten() {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(kind) = item.file_type() else { continue };
            if !kind.is_dir() && !item.file_name().eq_ignore_ascii_case("java.exe") {
                continue;
            }
            let Ok(meta) = item.metadata() else { continue };
            if !searchable(&meta) {
                continue;
            }
            if meta.is_dir() {
                let name = item.file_name();
                let path = item.path();
                if name.eq_ignore_ascii_case("$Recycle.Bin")
                    || name.eq_ignore_ascii_case("System Volume Information")
                    || excluded.contains(&path)
                {
                    continue;
                }
                push(path);
            } else if meta.is_file()
                && let Ok(exe) = item.path().canonicalize()
                && let Some(runtime) = Runtime::read(exe, origin)
            {
                self.found.lock().unwrap().push(runtime);
            }
        }
    }
}
