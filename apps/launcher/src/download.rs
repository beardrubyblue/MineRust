//! Verified Mojang downloads. No path or host supplied by a manifest is trusted implicitly.
use anyhow::{Context, Result, bail, ensure};
use futures_util::{TryStreamExt, stream};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};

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
    let mut res = http
        .get(trusted(url)?)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(bytes) = res.chunk().await? {
        ensure!(
            data.len() + bytes.len() <= 16 * 1024 * 1024,
            "Слишком большой манифест"
        );
        data.extend_from_slice(&bytes);
    }
    if let Some(hash) = hash {
        verify_digest(Sha1::new().chain_update(&data), hash)?;
    }
    serde_json::from_slice(&data).context("Не удалось прочитать ответ Mojang")
}

impl File {
    async fn cached(&self) -> Result<bool> {
        let mut file = match fs::File::open(&self.path).await {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if file.metadata().await?.len() != self.source.size {
            return Ok(false);
        }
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

    async fn install(&self, http: &Client, root: &Path) -> Result<()> {
        let src = &self.source;
        ensure!(hash_ok(&src.sha1), "Неверная сумма в описании файла");
        let url = trusted(&src.url)?;
        let dir = self.path.parent().context("Путь к файлу пуст")?;
        ensure!(dir.starts_with(root), "Файл вне каталога MineRust");
        fs::create_dir_all(dir).await?;
        ensure!(
            fs::canonicalize(dir)
                .await?
                .starts_with(fs::canonicalize(root).await?),
            "Каталог за пределами MineRust"
        );
        if fs::symlink_metadata(&self.path)
            .await
            .is_ok_and(|m| m.is_symlink())
        {
            bail!("Ссылка вместо файла")
        }
        if self.cached().await? {
            return Ok(());
        }

        let (temp, path) = tempfile::NamedTempFile::new_in(dir)?.into_parts();
        let mut out = fs::File::from_std(temp);
        let mut res = http.get(url).send().await?.error_for_status()?;
        let mut hash = Sha1::new();
        let mut size = 0;
        while let Some(chunk) = res.chunk().await? {
            size += chunk.len() as u64;
            ensure!(size <= src.size, "Размер файла больше ожидаемого");
            hash.update(&chunk);
            out.write_all(&chunk).await?;
        }
        ensure!(size == src.size, "Файл загружен не полностью");
        verify_digest(hash, &src.sha1)?;
        out.flush().await?;
        drop(out);
        path.persist(&self.path)?;
        Ok(())
    }
}

pub type Progress = Arc<AtomicUsize>;

pub async fn install(http: &Client, root: &Path, files: &[File], done: Progress) -> Result<()> {
    stream::iter(files.iter().map(Ok::<_, anyhow::Error>))
        .try_for_each_concurrent(8, |file| {
            let done = done.clone();
            async move {
                for attempt in 0..=2 {
                    match file.install(http, root).await {
                        Ok(()) => break,
                        Err(err)
                            if attempt < 2
                                && err.downcast_ref::<reqwest::Error>().is_some_and(|e| {
                                    e.is_timeout()
                                        || e.is_connect()
                                        || e.is_body()
                                        || e.status().is_some_and(|s| {
                                            s.is_server_error() || s.as_u16() == 429
                                        })
                                }) =>
                        {
                            tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                        }
                        Err(err) => {
                            return Err(err).with_context(|| {
                                format!(
                                    "Файл {}",
                                    file.path.file_name().unwrap_or_default().to_string_lossy()
                                )
                            });
                        }
                    }
                }
                done.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_path_and_origin_changes() {
        for s in [
            "../bad",
            "/home",
            "C:/root",
            r"..\file",
            "bin/file:ads",
            "con.txt",
            "nul",
            "bin/.../ok",
        ] {
            assert!(relative(s).is_err(), "{s}");
        }
        assert!(relative("lib/security/cacerts").is_ok());
        assert!(trusted("https://piston-meta.mojang.com.invalid/f").is_err());
        assert!(trusted("http://piston-meta.mojang.com/f").is_err());
    }
    #[tokio::test]
    async fn cache_verifies_content_not_just_size() {
        let root = tempfile::tempdir().unwrap();
        let file = File {
            source: Source {
                url: "https://libraries.minecraft.net/test".into(),
                size: 3,
                sha1: "a9993e364706816aba3e25717850c26c9cd0d89d".into(),
            },
            path: root.path().join("test"),
        };
        assert!(!file.cached().await.unwrap());
        fs::write(&file.path, b"abc").await.unwrap();
        file.install(&client().unwrap(), root.path()).await.unwrap();
        fs::write(&file.path, b"bad").await.unwrap();
        assert!(!file.cached().await.unwrap());
    }
}
