//! Staging for interrupted Mojang transfers. Only a verified file leaves this directory.
use super::{File, Progress, RequestBuilder, hash_ok, verify_digest};
use crate::storage::{folder, linked, regular};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{StatusCode, header};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};

const TTL: Duration = Duration::from_secs(7 * 86400);

fn directory(base: &Path) -> PathBuf {
    base.join("cache").join("partials")
}

// Inspect never creates or removes anything. Cleanup is restricted to regular
// files in our private directory whose names exactly match our staging format.
pub(super) fn inventory(base: &Path, cleanup: bool) -> Result<HashMap<String, u64>> {
    let dir = directory(base);
    let mut found = HashMap::new();
    if !folder(base, false)? || !folder(&base.join("cache"), false)? || !folder(&dir, false)? {
        return Ok(found);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(key) = name.strip_suffix(".part") else {
            continue;
        };
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_file() || linked(&meta) {
            continue;
        }
        if meta.len() == 0
            || meta
                .modified()
                .is_ok_and(|time| time.elapsed().is_ok_and(|age| age >= TTL))
        {
            if cleanup {
                let _ = std::fs::remove_file(entry.path());
            }
            continue;
        }
        found.insert(name, meta.len());
    }
    Ok(found)
}

pub(super) fn prepare(base: &Path) -> Result<()> {
    folder(&base.join("cache"), true)?;
    folder(&directory(base), true)?;
    Ok(())
}

pub(super) fn name(file: &File) -> String {
    use sha2::Digest;
    // The same object can occur in two different release directories.
    let mut key = sha2::Sha256::new();
    key.update(file.source.sha1.as_bytes());
    key.update(file.path.as_os_str().as_encoded_bytes());
    format!("{:x}.part", key.finalize())
}

pub(super) async fn saved(base: &Path, found: &HashMap<String, u64>, file: &File) -> Result<u64> {
    let key = name(file);
    let Some(&size) = found.get(&key) else {
        return Ok(0);
    };
    if size < file.source.size
        || (size == file.source.size && file.cached(base, &directory(base).join(key)).await?)
    {
        return Ok(size);
    }
    Ok(0)
}

fn valid_range(response: &reqwest::Response, offset: u64, size: u64) -> bool {
    let expected = format!("bytes {offset}-{}/{}", size.saturating_sub(1), size);
    offset > 0
        && offset < size
        && response
            .headers()
            .get(header::CONTENT_RANGE)
            .is_some_and(|v| v.as_bytes() == expected.as_bytes())
        && response.content_length().is_none_or(|n| n == size - offset)
}

// Never append to an existing file in place. Copy the prefix to a fresh
// inode and replace only our own directory entry, even for a hard link.
async fn start(path: &Path, prefix: u64, progress: &Progress) -> Result<(fs::File, Sha1)> {
    let dir = path.parent().context("Нет папки загрузки")?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    let (writer, temp) = tmp.into_parts();
    let mut writer = fs::File::from_std(writer);
    let mut hash = Sha1::new();
    if prefix > 0 {
        let mut reader = fs::File::open(path).await?.take(prefix);
        let mut buf = vec![0; 65536];
        while reader.limit() > 0 {
            progress.wait_until_running().await;
            let n = reader.read(&mut buf).await?;
            ensure!(n > 0, "Часть файла изменилась во время загрузки");
            writer.write_all(&buf[..n]).await?;
            hash.update(&buf[..n]);
        }
        writer.flush().await?;
    }
    temp.persist(path).map_err(|e| e.error)?;
    Ok((writer, hash))
}

pub(super) async fn fetch(
    file: &File,
    request: RequestBuilder,
    base: &Path,
    progress: &Progress,
) -> Result<()> {
    let src = &file.source;
    ensure!(hash_ok(&src.sha1), "Неверная сумма в описании файла");
    let path = directory(base).join(name(file));
    let mut offset = regular(&path)?.map_or(0, |m| m.len());
    // A shutdown or a locked destination may leave a complete file in staging.
    // Hash a new, independent copy before promoting it, even for a hard link.
    if offset == src.size && offset > 0 {
        let (writer, hash) = start(&path, offset, progress).await?;
        drop(writer);
        if verify_digest(hash, &src.sha1).is_ok() {
            let mut attempt = progress.attempt();
            attempt.reused(offset);
            publish(&path, file).await?;
            attempt.finish();
            return Ok(());
        }
    }
    if offset >= src.size && offset > 0 {
        fs::remove_file(&path).await?;
        offset = 0;
    }
    loop {
        let mut query = request
            .try_clone()
            .context("Не удалось повторить загрузку")?
            .header(header::ACCEPT_ENCODING, "identity");
        if offset > 0 {
            query = query.header(header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = progress.gated(query.send()).await?;
        match response.status() {
            StatusCode::OK => offset = 0,
            StatusCode::PARTIAL_CONTENT if valid_range(&response, offset, src.size) => (),
            StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE if offset > 0 => {
                fs::remove_file(&path).await?;
                offset = 0;
                continue;
            }
            _ => {
                response.error_for_status_ref()?;
                bail!("Источник вернул неожиданный статус")
            }
        }
        ensure!(
            response
                .content_length()
                .is_none_or(|n| n == src.size - offset),
            "Размер ответа не соответствует описанию файла"
        );
        let (mut writer, mut hash) = start(&path, offset, progress).await?;
        let mut attempt = progress.attempt();
        if offset > 0 {
            attempt.reused(offset);
        }
        let mut written = offset;
        while let Some(chunk) = progress.gated(response.chunk()).await? {
            let size = chunk.len() as u64;
            if size > src.size - written {
                drop(writer);
                fs::remove_file(&path).await?;
                bail!("Размер файла больше ожидаемого");
            }
            writer.write_all(&chunk).await?;
            hash.update(&chunk);
            written += size;
            attempt.record(size);
        }
        writer.flush().await?;
        drop(writer);
        if written != src.size {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "Файл загружен не полностью. Проверьте подключение и повторите установку",
            )
            .into());
        }
        if let Err(error) = verify_digest(hash, &src.sha1) {
            fs::remove_file(&path).await?;
            if offset > 0 {
                offset = 0;
                continue;
            }
            return Err(error);
        }
        publish(&path, file).await?;
        attempt.finish();
        return Ok(());
    }
}

async fn publish(path: &Path, file: &File) -> Result<()> {
    ensure!(
        regular(path)?.is_some_and(|m| m.len() == file.source.size),
        "Файл загрузки изменился"
    );
    fs::rename(path, &file.path).await?;
    Ok(())
}
