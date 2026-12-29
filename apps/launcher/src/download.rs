//! Verified Mojang downloads. No path or host supplied by a manifest is trusted implicitly.
mod partial;
mod progress;
pub use progress::{Progress, Stage, Transfer};

use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::{Client, RequestBuilder, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use tokio::{fs, io::AsyncReadExt};

const PARALLEL: usize = 8;

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("MineRust/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(25))
        .build()?)
}

#[derive(Clone, Debug, Deserialize)]
pub struct Source {
    pub url: String,
    pub sha1: String,
    pub size: u64,
}

#[derive(Debug)]
pub struct File {
    pub source: Source,
    pub path: PathBuf,
}

fn trusted(url: &str) -> Result<Url> {
    let url = Url::parse(url)?;
    ensure!(
        url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && matches!(
                url.host_str(),
                Some(
                    "piston-meta.mojang.com"
                        | "piston-data.mojang.com"
                        | "libraries.minecraft.net"
                        | "resources.download.minecraft.net"
                        | "launcher.mojang.com"
                        | "launchermeta.mojang.com"
                )
            ),
        "Неизвестный источник файлов"
    );
    Ok(url)
}

pub fn hash_ok(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn relative(value: &str) -> Result<&str> {
    ensure!(
        value.split('/').all(|s| {
            let first = s.split('.').next().unwrap_or("").to_ascii_uppercase();
            !s.is_empty()
                && !s.ends_with(['.', ' '])
                && !matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !(first.len() == 4
                    && (first.starts_with("COM") || first.starts_with("LPT"))
                    && first.as_bytes()[3].is_ascii_digit())
                && !s
                    .chars()
                    .any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c))
        }),
        "Недопустимый путь в манифесте"
    );
    Ok(value)
}

fn verify_digest(digest: Sha1, hash: &str) -> Result<()> {
    ensure!(
        hash_ok(hash)
            && digest
                .finalize()
                .iter()
                .enumerate()
                .all(|(i, byte)| u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16) == Ok(*byte)),
        "Не совпала контрольная сумма"
    );
    Ok(())
}

pub async fn json<T: DeserializeOwned>(http: &Client, url: &str, hash: Option<&str>) -> Result<T> {
    let url = trusted(url)?;
    manifest(|| http.get(url.clone()), hash).await
}

// Bound the whole retry sequence. Never include a request URL or a response
// body in the user-facing error. Bad sources, JSON and digests are terminal.
async fn manifest<T: DeserializeOwned>(
    request: impl Fn() -> RequestBuilder,
    hash: Option<&str>,
) -> Result<T> {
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
    if let Some(hash) = hash {
        verify_digest(Sha1::new().chain_update(&bytes), hash)?;
    }
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("Не удалось прочитать ответ Mojang"))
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
            data.len() + bytes.len() <= 16 * 1024 * 1024,
            "Слишком большой манифест"
        );
        data.extend_from_slice(&bytes);
    }
    Ok(data)
}

#[derive(Clone, Copy, Debug)]
pub struct Estimate {
    pub cached: usize,
    pub missing: usize,
    pub bytes: u64,
    pub disk_bytes: u64,
    pub available: u64,
}

pub fn format_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    const GIB: u64 = MIB * 1024;
    match bytes {
        n if n >= GIB => format!("{:.1} ГиБ", n as f64 / GIB as f64),
        n if n >= MIB => format!("{:.1} МиБ", n as f64 / MIB as f64),
        n if n >= KIB => format!("{:.1} КиБ", n as f64 / KIB as f64),
        n => format!("{n} Б"),
    }
    .replace('.', ",")
}

impl Estimate {
    pub fn check_space(&self) -> Result<()> {
        ensure!(
            self.available >= self.disk_bytes,
            "Недостаточно места. Нужно {}, свободно {}. Освободите ещё {}",
            format_size(self.disk_bytes),
            format_size(self.available),
            format_size(self.disk_bytes - self.available),
        );
        Ok(())
    }
}

struct Pending<'a> {
    file: &'a File,
    index: usize,
    url: Url,
}

struct Queue<'a> {
    pending: Vec<Pending<'a>>,
    estimate: Estimate,
    saved: u64,
}

fn disk_space(root: &Path) -> Result<fs4::FsStats> {
    // A read-only preview must work before the first installation creates the directory.
    for dir in root.ancestors() {
        if dir.try_exists()? {
            return Ok(fs4::statvfs(dir)?);
        }
    }
    bail!("Каталог установки недоступен")
}

fn estimate(pending: &[Pending<'_>], total: usize, available: u64, block: u64) -> Result<Estimate> {
    let mut bytes = 0u64;
    let mut disk_bytes = 0u64;
    let block = block.max(1);
    for entry in pending {
        let size = entry.file.source.size;
        // Reserve room for a verified replacement while the old file is still in use.
        let allocated = size
            .checked_next_multiple_of(block)
            .context("Неверный размер файла")?;
        bytes = bytes
            .checked_add(size)
            .context("Слишком большой объём загрузки")?;
        disk_bytes = disk_bytes
            .checked_add(allocated)
            .context("Слишком большой объём установки")?;
    }
    Ok(Estimate {
        cached: total - pending.len(),
        missing: pending.len(),
        bytes,
        disk_bytes,
        available,
    })
}

async fn scan<'a>(root: &Path, files: &'a [File], progress: &Progress) -> Result<Queue<'a>> {
    progress.set(Stage::Checking {
        checked: 0,
        total: files.len(),
    });
    let base = match fs::canonicalize(root).await {
        Ok(dir) => Some(dir),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e).context("Не удалось открыть каталог MineRust"),
    };
    let base = base.as_deref();
    let mut checks = stream::iter(0..files.len())
        .map(|index| async move {
            let file = &files[index];
            let result = file
                .inspect(root, base, index)
                .await
                .with_context(|| file.label())?;
            progress.checked();
            Ok::<_, anyhow::Error>(result)
        })
        .buffer_unordered(PARALLEL);
    let mut pending = Vec::new();
    while let Some(item) = checks.try_next().await? {
        if let Some(entry) = item {
            pending.push(entry);
        }
    }
    let dir = root.to_path_buf();
    let (stats, parts) = tokio::task::spawn_blocking(move || {
        Ok::<_, anyhow::Error>((disk_space(&dir)?, partial::inventory(&dir, false)?))
    })
    .await?
    .context("Не удалось проверить диск и кэш загрузок")?;
    let mut estimate = estimate(
        &pending,
        files.len(),
        stats.available_space(),
        stats.allocation_granularity(),
    )?;
    // Reserve room for a full replacement if the server doesn't honor Range.
    let saved = pending.iter().map(|p| partial::saved(&parts, p.file)).sum();
    estimate.bytes -= saved;
    Ok(Queue {
        pending,
        estimate,
        saved,
    })
}

pub async fn inspect(root: &Path, files: &[File], progress: Progress) -> Result<Estimate> {
    Ok(scan(root, files, &progress).await?.estimate)
}

pub async fn inspect_plan(
    root: &Path,
    plan: &crate::catalog::Plan,
    progress: Progress,
) -> Result<(Estimate, bool)> {
    let queue = scan(root, &plan.files, &progress).await?;
    let needs_runtime = queue
        .pending
        .iter()
        .any(|entry| entry.index < plan.runtime_count);
    Ok((queue.estimate, needs_runtime))
}

impl File {
    fn label(&self) -> String {
        format!(
            "Файл {}",
            self.path.file_name().unwrap_or_default().to_string_lossy()
        )
    }

    async fn inspect(
        &self,
        root: &Path,
        base: Option<&Path>,
        index: usize,
    ) -> Result<Option<Pending<'_>>> {
        ensure!(
            hash_ok(&self.source.sha1),
            "Неверная сумма в описании файла"
        );
        let url = trusted(&self.source.url)?;
        let relative = self
            .path
            .strip_prefix(root)
            .context("Файл вне каталога MineRust")?;
        ensure!(
            relative.file_name().is_some()
                && relative
                    .components()
                    .all(|c| matches!(c, Component::Normal(_))),
            "Недопустимый путь установки"
        );
        if let Some(base) = base
            && self.cached(base).await?
        {
            return Ok(None);
        }
        Ok(Some(Pending {
            file: self,
            index,
            url,
        }))
    }

    async fn cached(&self, base: &Path) -> Result<bool> {
        let meta = match fs::symlink_metadata(&self.path).await {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        ensure!(meta.is_file(), "Ожидался обычный файл");
        ensure!(
            fs::canonicalize(&self.path).await?.starts_with(base),
            "Файл вне каталога MineRust"
        );
        if meta.len() != self.source.size {
            return Ok(false);
        }
        let mut file = fs::File::open(&self.path).await?;
        let mut hash = Sha1::new();
        let mut buf = vec![0u8; 65536];
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(verify_digest(hash, &self.source.sha1).is_ok())
    }

    async fn fetch(&self, request: RequestBuilder, base: &Path, progress: &Progress) -> Result<()> {
        let dir = self.path.parent().context("Путь к файлу пуст")?;
        fs::create_dir_all(dir).await?;
        ensure!(
            fs::canonicalize(dir).await?.starts_with(base),
            "Каталог за пределами MineRust"
        );
        if fs::symlink_metadata(&self.path)
            .await
            .is_ok_and(|m| !m.is_file())
        {
            bail!("Ожидался обычный файл")
        }
        partial::fetch(self, request, base, progress).await
    }
}

fn retryable(err: &anyhow::Error) -> bool {
    if err
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == ErrorKind::UnexpectedEof)
    {
        return true;
    }
    err.downcast_ref::<reqwest::Error>().is_some_and(|e| {
        e.is_timeout()
            || e.is_connect()
            || e.is_body()
            // Response::chunk reports an early EOF as a decode error.
            || e.is_decode()
            || e.status()
                .is_some_and(|s| s.is_server_error() || s.as_u16() == 429)
    })
}

fn install_error(error: anyhow::Error) -> anyhow::Error {
    if error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == ErrorKind::StorageFull)
    {
        return anyhow::anyhow!(
            "Место на диске закончилось. Освободите место и повторите установку"
        );
    }
    if let Some(err) = error.downcast_ref::<reqwest::Error>() {
        if let Some(status) = err.status() {
            return anyhow::anyhow!(
                "Сервер загрузки вернул HTTP {}. Повторите установку позже",
                status.as_u16()
            );
        }
        return anyhow::anyhow!("Загрузка прервана. Проверьте подключение и повторите установку");
    }
    error
}

fn retry_delay(err: &anyhow::Error, attempt: u32) -> Option<Duration> {
    if !retryable(err) {
        return None;
    }
    let offline = err
        .downcast_ref::<reqwest::Error>()
        .is_some_and(|e| e.is_connect() || e.is_timeout());
    let retries = if offline { 9 } else { 2 };
    (attempt < retries).then(|| Duration::from_secs((1u64 << attempt).min(15)))
}

async fn transfer_files(
    base: &Path,
    pending: Vec<Pending<'_>>,
    progress: &Progress,
    request: &(impl Fn(Url) -> RequestBuilder + Sync),
) -> Result<()> {
    stream::iter(pending.into_iter().map(Ok::<_, anyhow::Error>))
        .try_for_each_concurrent(PARALLEL, |entry| async move {
            let mut attempt = 0;
            loop {
                progress.wait_until_running().await;
                let query = request(entry.url.clone());
                let Err(err) = entry.file.fetch(query, base, progress).await else {
                    return Ok(());
                };
                let Some(delay) = retry_delay(&err, attempt) else {
                    return Err(install_error(err)).with_context(|| entry.file.label());
                };
                progress.backoff(delay).await;
                attempt += 1;
            }
        })
        .await
}

// Keep one space estimate and one set of byte counters across the Java probe.
// The manifest orders the runtime first, but the parallel scan can finish out of order.
async fn transfer_in_order(
    root: &Path,
    queue: Queue<'_>,
    progress: &Progress,
    request: impl Fn(Url) -> RequestBuilder + Sync,
    runtime_count: usize,
    validate: impl Future<Output = Result<()>>,
) -> Result<()> {
    let stats = queue.estimate;
    stats.check_space()?;
    let base = if queue.pending.is_empty() {
        root.to_owned()
    } else {
        fs::create_dir_all(root).await?;
        let base = fs::canonicalize(root).await?;
        let dir = base.clone();
        tokio::task::spawn_blocking(move || partial::inventory(&dir, true)).await??;
        base
    };
    progress.set(Stage::Downloading {
        received: 0,
        bytes: stats.bytes + queue.saved,
        finished: 0,
        files: stats.missing,
    });
    let pending = if runtime_count == 0 {
        queue.pending
    } else {
        let (java, client) = queue
            .pending
            .into_iter()
            .partition(|p| p.index < runtime_count);
        transfer_files(&base, java, progress, &request).await?;
        let completed = progress.begin_java_probe().await;
        validate.await?;
        progress.set(completed);
        client
    };
    transfer_files(&base, pending, progress, &request).await?;
    progress.wait_until_running().await;
    progress.set(Stage::Ready);
    Ok(())
}

async fn transfer(
    root: &Path,
    queue: Queue<'_>,
    progress: &Progress,
    request: impl Fn(Url) -> RequestBuilder + Sync,
) -> Result<()> {
    transfer_in_order(root, queue, progress, request, 0, async { Ok(()) }).await
}

pub async fn install(http: &Client, root: &Path, files: &[File], progress: Progress) -> Result<()> {
    if files.is_empty() {
        progress.set(Stage::Ready);
        return Ok(());
    }
    let queue = scan(root, files, &progress).await?;
    transfer(root, queue, &progress, |url| http.get(url)).await
}

pub async fn install_with_java(
    http: &Client,
    root: &Path,
    files: &[File],
    runtime_count: usize,
    progress: Progress,
    validate: impl Future<Output = Result<()>>,
    checkpoint: impl Future<Output = Result<()>>,
) -> Result<()> {
    ensure!(runtime_count <= files.len(), "Неверный план установки Java");
    let probe = if runtime_count == 0 {
        progress.validating_java();
        validate.await?;
        None
    } else {
        Some(validate)
    };
    let queue = scan(root, files, &progress).await?;
    queue.estimate.check_space()?;
    if !queue.pending.is_empty() {
        checkpoint
            .await
            .context("Не удалось сохранить состояние установки")?;
    }
    let Some(validate) = probe else {
        return transfer(root, queue, &progress, |url| http.get(url)).await;
    };
    transfer_in_order(
        root,
        queue,
        &progress,
        |url| http.get(url),
        runtime_count,
        validate,
    )
    .await
}

#[cfg(test)]
mod tests;
