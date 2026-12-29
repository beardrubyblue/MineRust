//! A local copy is usable only with the digest supplied by its parent
//! manifest. The two mutable indexes always come from the network.
use super::{hash_ok, retryable, trusted, verify_digest};
use crate::storage::{folder, read_limited, replace};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, RequestBuilder};
use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIMIT: usize = 16 * 1024 * 1024;

pub async fn json<T: DeserializeOwned>(
    http: &Client,
    url: &str,
    cache: Option<(&Path, &str)>,
) -> Result<T> {
    let url = trusted(url)?;
    manifest(|| http.get(url.clone()), cache).await
}

struct Entry {
    root: PathBuf,
    name: String,
}

impl Entry {
    fn new(root: &Path, hash: &str) -> Self {
        Self {
            root: root.into(),
            name: format!("{hash}.json"),
        }
    }

    fn directory(&self, create: bool) -> Result<PathBuf> {
        let cache = self.root.join("cache");
        // A preview on a machine without a profile must not create one.
        ensure!(
            folder(&self.root, false)? && folder(&cache, create)?,
            "Кэш недоступен"
        );
        Ok(cache.join("manifests"))
    }

    fn write(self, data: &[u8]) -> Result<()> {
        let dir = self.directory(true)?;
        folder(&dir, true)?;
        replace(&dir, &self.name, data)
    }
}

pub(super) async fn cached(root: &Path, hash: &str) -> Option<Vec<u8>> {
    if !hash_ok(hash) {
        return None;
    }
    let entry = Entry::new(root, hash);
    let bytes = tokio::task::spawn_blocking(move || {
        read_limited(&entry.directory(false)?, &entry.name, LIMIT as u64)
    })
    .await
    .ok()?
    .ok()??;
    verify_digest(Sha1::new().chain_update(&bytes), hash).ok()?;
    Some(bytes)
}

pub(super) async fn manifest<T: DeserializeOwned>(
    request: impl Fn() -> RequestBuilder,
    cache: Option<(&Path, &str)>,
) -> Result<T> {
    let (bytes, entry) = load(request, cache).await?;
    let parsed = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("Не удалось прочитать ответ Mojang"))?;
    if let Some(entry) = entry {
        // A read-only disk, locked cache or failed write must not discard a valid response.
        let _ = tokio::task::spawn_blocking(move || entry.write(&bytes)).await;
    }
    Ok(parsed)
}

async fn load(
    request: impl Fn() -> RequestBuilder,
    cache: Option<(&Path, &str)>,
) -> Result<(Vec<u8>, Option<Entry>)> {
    if let Some((root, hash)) = cache {
        ensure!(hash_ok(hash), "Неверная сумма манифеста");
        if let Some(bytes) = cached(root, hash).await {
            return Ok((bytes, None));
        }
    }
    let bytes = tokio::time::timeout(Duration::from_secs(30), async {
        for delay in [300, 900] {
            match manifest_bytes(request()).await {
                Err(e) if retryable(&e) => tokio::time::sleep(Duration::from_millis(delay)).await,
                result => return result,
            }
        }
        manifest_bytes(request()).await
    })
    .await
    .context("Mojang не ответил за 30 секунд. Повторите попытку")?
    .map_err(|error| {
        if let Some(http) = error.downcast_ref::<reqwest::Error>() {
            return match http.status() {
                Some(status) => anyhow::anyhow!("Сервис Mojang вернул HTTP {}", status.as_u16()),
                None => anyhow::anyhow!("Связь с Mojang прервалась. Проверьте подключение"),
            };
        }
        error
    })?;
    if let Some((_, hash)) = cache {
        verify_digest(Sha1::new().chain_update(&bytes), hash)?;
    }
    Ok((bytes, cache.map(|(root, hash)| Entry::new(root, hash))))
}

async fn manifest_bytes(request: RequestBuilder) -> Result<Vec<u8>> {
    let mut res = request
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?;
    ensure!(
        res.status().is_success(),
        "Неожиданный ответ сервиса Mojang"
    );
    let mut data = Vec::new();
    while let Some(bytes) = res.chunk().await? {
        ensure!(
            data.len() + bytes.len() <= LIMIT,
            "Слишком большой манифест"
        );
        data.extend_from_slice(&bytes);
    }
    Ok(data)
}
