//! Shared local file checks for installed versions and launcher logs.
mod usage;
use anyhow::{Result, ensure};
use std::fs::{self, Metadata};
use std::io::{ErrorKind, Read};
use std::path::Path;
pub use usage::Usage;

pub fn disk_space(root: &Path) -> Result<fs4::FsStats> {
    for dir in root.ancestors() {
        if dir.try_exists()? {
            return Ok(fs4::statvfs(dir)?);
        }
    }
    anyhow::bail!("Каталог установки недоступен")
}

pub fn replace(root: &Path, name: &str, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let path = root.join(name);
    regular(&path)?;
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub fn linked(meta: &Metadata) -> bool {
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
            ensure!(
                !linked(&meta),
                "Ссылки в каталоге MineRust не поддерживаются"
            );
            Ok(Some(meta))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn folder(path: &Path, create: bool) -> Result<bool> {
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
    ensure!(meta.is_dir(), "Ожидался каталог");
    Ok(true)
}

pub fn regular(path: &Path) -> Result<Option<Metadata>> {
    let meta = metadata(path)?;
    ensure!(
        meta.as_ref().is_none_or(Metadata::is_file),
        "Ожидался обычный файл"
    );
    Ok(meta)
}

// Bound the read itself as well as the initial length check. The caller
// checks any ancestors of this directory below the MineRust root.
pub fn read_limited(dir: &Path, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    if !folder(dir, false)? {
        return Ok(None);
    }
    let path = dir.join(name);
    let Some(meta) = regular(&path)? else {
        return Ok(None);
    };
    ensure!(meta.len() <= limit, "Файл слишком большой");
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Файл слишком большой");
    Ok(Some(bytes))
}
