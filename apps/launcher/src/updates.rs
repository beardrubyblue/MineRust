//! Windows launcher updates from the public MineRust repository.
//! No authentication, game client or Minecraft download rules are involved.
mod install;
pub use install::Launcher;
#[cfg(test)]
pub(crate) mod tests;

use crate::{
    download::Progress,
    storage::{folder, regular},
};
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Response, StatusCode, Url, header};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::NamedTempFile;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const SUPPORTED: bool = cfg!(all(windows, target_arch = "x86_64"));
const API: &str = "https://api.github.com/repos/beardrubyblue/MineRust/releases";
const ASSET: &str = "MineRust-windows-x86_64.exe";
const MAX_SIZE: u64 = 128 * 1024 * 1024;
const MAX_METADATA: usize = 512 * 1024;

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    id: u64,
    state: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Update {
    pub version: Version,
    pub size: u64,
    id: u64,
    sha256: [u8; 32],
}

#[derive(Clone, Debug)]
pub enum Check {
    NoRelease,
    Current,
    Available(Update),
    Ready(Update),
}

fn select(raw: &[u8], current: &Version) -> Result<Option<Update>> {
    let release: Release = serde_json::from_slice(raw).context("Неверный ответ GitHub")?;
    ensure!(
        !release.draft && !release.prerelease,
        "Выпуск не опубликован как стабильный"
    );
    let version = release
        .tag_name
        .strip_prefix('v')
        .and_then(|tag| Version::parse(tag).ok())
        .context("Неверный тег выпуска")?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "Нужен стабильный выпуск"
    );
    if version <= *current {
        return Ok(None);
    }
    let mut assets = release.assets.into_iter().filter(|a| a.name == ASSET);
    let asset = assets.next().context("Нет сборки Windows x64")?;
    ensure!(
        assets.next().is_none()
            && asset.id != 0
            && asset.state == "uploaded"
            && (1..=MAX_SIZE).contains(&asset.size),
        "Неверные данные сборки"
    );
    // Use GitHub's upload digest, never a checksum read from the download URL.
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context("У сборки отсутствует SHA-256")?;
    Ok(Some(Update {
        version,
        size: asset.size,
        id: asset.id,
        sha256: parse_digest(digest)?,
    }))
}

fn parse_digest(digest: &str) -> Result<[u8; 32]> {
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Неверная сумма SHA-256"
    );
    let mut hash = [0; 32];
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digest[2 * i..2 * i + 2], 16)?;
    }
    Ok(hash)
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("MineRust/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .read_timeout(Duration::from_secs(20))
        .build()?)
}

pub async fn check(root: PathBuf) -> Result<Check> {
    let response = client()?
        .get(format!("{API}/latest"))
        .header(header::ACCEPT, "application/vnd.github+json")
        .timeout(Duration::from_secs(12))
        .send()
        .await?;
    check_response(response, root, &Version::parse(CURRENT)?).await
}

async fn check_response(mut response: Response, root: PathBuf, current: &Version) -> Result<Check> {
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(Check::NoRelease);
    }
    ensure!(
        response.status() == StatusCode::OK,
        "Каталог GitHub недоступен"
    );
    let mut body = Vec::new();
    while let Some(bytes) = response.chunk().await? {
        ensure!(
            body.len() + bytes.len() <= MAX_METADATA,
            "Слишком большой ответ GitHub"
        );
        body.extend_from_slice(&bytes);
    }
    let Some(update) = select(&body, current)? else {
        return Ok(Check::Current);
    };
    let candidate = update.clone();
    let ready = tokio::task::spawn_blocking(move || {
        let path = staging(&root, false)?;
        candidate.verify(&path)
    })
    .await?
    .is_ok();
    Ok(if ready {
        Check::Ready(update)
    } else {
        Check::Available(update)
    })
}

// Asset IDs and the repository are pinned independently of URLs in the JSON.
// Only accept one HTTPS hop to GitHub's release storage, without API headers.
fn redirect(location: &str) -> Result<Url> {
    let url = Url::parse(location)?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && url.fragment().is_none()
            && matches!(
                url.host_str(),
                Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
            ),
        "Неизвестный адрес загрузки"
    );
    Ok(url)
}

fn staging(root: &Path, create: bool) -> Result<PathBuf> {
    let dir = root.join("updates");
    ensure!(
        folder(root, create)? && folder(&dir, create)?,
        "Хранилище обновлений недоступно"
    );
    let path = dir.join("launcher-x64.pending");
    regular(&path)?;
    Ok(path)
}

impl Update {
    // On Windows retain this handle through process creation. Other handles
    // may read the image but cannot replace or modify it during that time.
    fn verify(&self, path: &Path) -> Result<std::fs::File> {
        ensure!(
            regular(path)?.is_some_and(|m| m.len() == self.size),
            "Размер обновления изменился"
        );
        let mut options = std::fs::File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1); // FILE_SHARE_READ
        }
        let file = options.open(path)?;
        let mut hash = Sha256::new();
        let size = io::copy(&mut io::Read::take(&file, self.size + 1), &mut hash)?;
        ensure!(
            size == self.size && hash.finalize()[..] == self.sha256,
            "Не совпала сумма SHA-256"
        );
        Ok(file)
    }

    pub async fn download(&self, root: PathBuf, progress: &Progress) -> Result<()> {
        let http = client()?;
        let mut response = progress
            .gated(
                http.get(format!("{API}/assets/{}", self.id))
                    .header(header::ACCEPT, "application/octet-stream")
                    .send(),
            )
            .await?;
        if response.status() == StatusCode::FOUND {
            let location = response
                .headers()
                .get(header::LOCATION)
                .context("Нет ссылки")?
                .to_str()?;
            response = progress.gated(http.get(redirect(location)?).send()).await?;
        }
        self.stage(response, &root, progress).await
    }

    async fn stage(&self, mut response: Response, root: &Path, progress: &Progress) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        ensure!(response.status() == StatusCode::OK, "Сборка недоступна");
        if let Some(size) = response.content_length() {
            ensure!(size == self.size, "Неверный размер обновления");
        }
        let dest = staging(root, true)?;
        let (file, temp) = NamedTempFile::new_in(dest.parent().context("Нет папки")?)?.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut hash = Sha256::new();
        let mut size = 0;
        let mut attempt = progress.attempt();
        // Keep a network budget independent of deliberate user pauses.
        let mut remaining = Duration::from_secs(120);
        while let Some(chunk) = progress
            .gated(async {
                let start = std::time::Instant::now();
                let result = tokio::time::timeout(remaining, response.chunk()).await;
                remaining = remaining.saturating_sub(start.elapsed());
                result
            })
            .await??
        {
            size += chunk.len() as u64;
            ensure!(size <= self.size, "Сборка больше заявленного размера");
            file.write_all(&chunk).await?;
            hash.update(&chunk);
            attempt.record(chunk.len() as u64);
        }
        ensure!(
            size == self.size && hash.finalize()[..] == self.sha256,
            "Проверка обновления не пройдена"
        );
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        temp.persist(dest)?;
        attempt.finish();
        Ok(())
    }
}
