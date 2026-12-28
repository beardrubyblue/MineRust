//! Local MineRust installations. All paths are derived from a numeric release ID.
//! The record is a completion hint, never a source of download URLs or launch arguments.
use crate::catalog::{Plan, supported_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[cfg(test)]
pub(crate) mod tests;

const RECORD: &str = ".minerust-install.json";
const CLIENT: &str = "client.jar";
const LOCK: &str = ".minerust.lock";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Installed,
    Unverified,
    Incomplete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub bytes: u64,
    pub state: State,
    modified: Option<SystemTime>,
    record: Option<Record>,
}
impl Entry {
    pub fn java(&self) -> Option<u32> {
        self.record.as_ref().map(|record| record.java)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Record {
    id: String,
    client_bytes: u64,
    java: u32,
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reparse points include Windows directory junctions.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(!linked(&meta), "Ссылки в каталоге версии не поддерживаются");
            Ok(Some(meta))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn folder(path: &Path, create: bool) -> Result<bool> {
    if create && metadata(path)?.is_none() {
        match fs::create_dir(path) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
    }
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    ensure!(meta.is_dir(), "Ожидался каталог версии");
    Ok(true)
}

fn versions(root: &Path, create: bool) -> Result<Option<PathBuf>> {
    let path = root.join("versions");
    Ok((folder(root, create)? && folder(&path, create)?).then_some(path))
}

fn directory(root: &Path, id: &str, create: bool) -> Result<PathBuf> {
    ensure!(supported_id(id), "Недопустимый номер версии");
    let dir = versions(root, create)?
        .context("Нет установленных версий")?
        .join(id);
    ensure!(folder(&dir, create)?, "Версия уже удалена");
    Ok(dir)
}

fn regular(path: &Path) -> Result<Option<Metadata>> {
    let meta = metadata(path)?;
    ensure!(
        meta.as_ref().is_none_or(Metadata::is_file),
        "Ожидался обычный файл"
    );
    Ok(meta)
}

fn read_entry(dir: &Path, id: String) -> Result<Option<Entry>> {
    let client = regular(&dir.join(CLIENT))?;
    let path = dir.join(RECORD);
    let record = if let Some(meta) = regular(&path)? {
        ensure!(meta.len() <= 4096, "Запись об установке повреждена");
        serde_json::from_slice::<Record>(&fs::read(path)?)
            .ok()
            .filter(|v| v.id == id)
    } else {
        None
    };
    let bytes = client.as_ref().map_or(0, Metadata::len);
    let state = match (&record, &client) {
        // Java alone, a leftover game directory or a lock file is not an installation.
        (None, None) => return Ok(None),
        (Some(record), Some(_)) if bytes != 0 && bytes == record.client_bytes => State::Installed,
        (None, Some(_)) if bytes != 0 => State::Unverified,
        _ => State::Incomplete,
    };
    Ok(Some(Entry {
        id,
        bytes,
        state,
        modified: client.and_then(|m| m.modified().ok()),
        record,
    }))
}

pub fn scan(root: &Path) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let Some(versions) = versions(root, false)? else {
        return Ok(entries);
    };
    for item in fs::read_dir(versions)? {
        let item = item?;
        let Some(id) = item
            .file_name()
            .to_str()
            .filter(|s| supported_id(s))
            .map(str::to_owned)
        else {
            continue;
        };
        let meta = fs::symlink_metadata(item.path())?;
        if !meta.is_dir() || linked(&meta) {
            continue;
        }
        if let Ok(Some(entry)) = read_entry(&item.path(), id) {
            entries.push(entry);
        }
    }
    let parts = |s: &str| {
        s.split('.')
            .filter_map(|n| n.parse::<u32>().ok())
            .collect::<Vec<_>>()
    };
    entries.sort_by_cached_key(|e| std::cmp::Reverse(parts(&e.id)));
    Ok(entries)
}

pub fn open_folder(root: &Path, id: &str) -> Result<PathBuf> {
    let dir = directory(root, id, false)?;
    let game = dir.join("game");
    if folder(&game, false)? {
        Ok(game)
    } else {
        Ok(dir)
    }
}

// Keep this file handle alive through download and JVM exit. Locks also apply across
// MineRust processes. A stale lock file on disk does not prevent a new launch.
#[derive(Debug)]
pub struct Lease {
    _lock: File,
    dir: PathBuf,
}

impl Lease {
    fn acquire(root: &Path, id: &str, create: bool) -> Result<Self> {
        let dir = directory(root, id, create)?;
        let path = dir.join(LOCK);
        regular(&path)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        lock.try_lock()
            .context("Версия занята. Закройте игру или дождитесь окончания установки")?;
        regular(&dir.join(CLIENT))?;
        regular(&dir.join(RECORD))?;
        folder(&dir.join("game"), false)?;
        folder(&dir.join("natives"), false)?;
        Ok(Self { _lock: lock, dir })
    }

    pub fn install(root: &Path, id: &str) -> Result<Self> {
        Self::acquire(root, id, true)
    }

    pub fn complete(&self, plan: &Plan) -> Result<()> {
        let client = self.dir.join(CLIENT);
        let source = &plan
            .files
            .iter()
            .find(|f| f.path == client)
            .context("В плане нет клиента выбранной версии")?
            .source;
        ensure!(
            self.dir
                .file_name()
                .is_some_and(|id| id == plan.version.id.as_str()),
            "Версия установки изменилась"
        );
        let meta = regular(&client)?.context("Клиент не найден после установки")?;
        ensure!(
            meta.len() == source.size && source.size > 0,
            "Размер клиента изменился"
        );
        let record = Record {
            id: plan.version.id.clone(),
            client_bytes: source.size,
            java: plan.version.java_version.major_version,
        };
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer(&mut file, &record)?;
        file.flush()?;
        file.persist(self.dir.join(RECORD))?;
        Ok(())
    }
}

pub fn uninstall(root: &Path, expected: &Entry) -> Result<()> {
    let lease = Lease::acquire(root, &expected.id, false)?;
    let current = read_entry(&lease.dir, expected.id.clone())?;
    ensure!(
        current.as_ref() == Some(expected),
        "Файлы версии изменились. Обновите список"
    );
    // Never walk a directory tree here. Worlds, config, shared caches and Java stay intact.
    for name in [CLIENT, RECORD] {
        let path = lease.dir.join(name);
        if regular(&path)?.is_some() {
            fs::remove_file(path).context("Не удалось удалить файл установки")?;
        }
    }
    Ok(())
}
