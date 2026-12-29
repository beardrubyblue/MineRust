use crate::download::{self, File, Source, hash_ok, relative};
use crate::java;
use crate::settings::Settings;
use crate::storage::{folder, read_limited, replace};
use anyhow::{Context, Result, ensure};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) const VERSIONS: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RUNTIMES: &str = "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Release {
    pub id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    sha1: String,
    #[serde(rename = "releaseTime")]
    pub released: String,
}

// Only numeric vanilla releases with modern, classpath-based native dependencies.
pub fn supported_id(id: &str) -> bool {
    let mut parts = id.split('.');
    let major = parts.next().and_then(|v| v.parse::<u32>().ok());
    let minor = parts.next().and_then(|v| v.parse::<u32>().ok());
    minor.is_some()
        && id
            .split('.')
            .all(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok())
        && (matches!(major, Some(2..)) || (major == Some(1) && matches!(minor, Some(19..))))
}

impl Release {
    pub fn supported(&self) -> bool {
        self.kind == "release" && hash_ok(&self.sha1) && supported_id(&self.id)
    }
}

// A local listing can populate the picker, never supply a URL, a digest
// or any arguments for launching a process. Only Mojang can supply a plan.
const SNAPSHOT: &str = "releases.json";

fn listing(releases: &[Release]) -> impl Iterator<Item = (&str, &str)> {
    releases
        .iter()
        .map(|r| (r.id.as_str(), r.released.as_str()))
}

// Cached rows deliberately have no URLs/hashes. Comparing full Release
// values would rewrite and sync releases.json on every startup.
pub fn same_listing(previous: &[Release], current: &[Release]) -> bool {
    listing(previous).eq(listing(current))
}

pub fn remember(root: &Path, releases: &[Release]) -> Result<()> {
    if !folder(root, false)? {
        return Ok(());
    }
    let cache = root.join("cache");
    folder(&cache, true)?;
    ensure!(
        !releases.is_empty() && releases.iter().all(Release::supported),
        "Неверный каталог"
    );
    let rows: Vec<_> = listing(releases).collect();
    replace(&cache, SNAPSHOT, &serde_json::to_vec(&rows)?)
}

pub fn saved_releases(root: &Path) -> Result<Vec<Release>> {
    if !folder(root, false)? {
        return Ok(vec![]);
    }
    let Some(raw) = read_limited(&root.join("cache"), SNAPSHOT, 128 * 1024)? else {
        return Ok(vec![]);
    };
    let rows: Vec<(String, String)> = serde_json::from_slice(&raw)?;
    let mut seen = HashSet::new();
    Ok(rows
        .into_iter()
        .filter(|(id, date)| {
            id.len() <= 24
                && supported_id(id)
                && date.len() <= 40
                && chrono::DateTime::parse_from_rfc3339(date).is_ok()
                && seen.insert(id.clone())
        })
        .map(|(id, released)| Release {
            id,
            released,
            kind: "cached".into(),
            url: String::new(),
            sha1: String::new(),
        })
        .collect())
}

impl std::fmt::Display for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.id)
    }
}

#[derive(Deserialize)]
struct Index {
    versions: Vec<Release>,
}

pub async fn releases(http: &Client) -> Result<Vec<Release>> {
    let mut index: Index = download::json(http, VERSIONS, None)
        .await
        .context("Не удалось получить каталог Mojang")?;
    index.versions.retain(Release::supported);
    ensure!(!index.versions.is_empty(), "Нет поддерживаемых выпусков");
    Ok(index.versions)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub main_class: String,
    pub arguments: Arguments,
    pub java_version: Java,
    libraries: Vec<Library>,
    downloads: ClientDownload,
    asset_index: AssetIndex,
    logging: Option<Logging>,
}

#[derive(Debug, Deserialize)]
pub struct Arguments {
    pub game: Vec<Value>,
    pub jvm: Vec<Value>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Java {
    pub component: String,
    pub major_version: u32,
}
#[derive(Debug, Deserialize)]
struct ClientDownload {
    client: Source,
}
#[derive(Debug, Deserialize)]
struct Library {
    downloads: LibraryFiles,
    rules: Option<Value>,
    natives: Option<Value>,
}
#[derive(Debug, Deserialize)]
struct LibraryFiles {
    artifact: Option<Artifact>,
}
#[derive(Debug, Deserialize)]
struct Artifact {
    path: String,
    #[serde(flatten)]
    file: Source,
}
#[derive(Debug, Deserialize)]
struct AssetIndex {
    id: String,
    #[serde(flatten)]
    file: Source,
}
#[derive(Debug, Deserialize)]
struct Logging {
    client: LogConfig,
}
#[derive(Debug, Deserialize)]
struct LogConfig {
    argument: String,
    file: AssetIndex,
}
#[derive(Deserialize)]
struct Assets {
    objects: BTreeMap<String, Asset>,
}
#[derive(Deserialize)]
struct Asset {
    hash: String,
    size: u64,
}
#[derive(Deserialize)]
struct Runtime {
    manifest: Source,
}
#[derive(Deserialize)]
struct RuntimeFiles {
    files: BTreeMap<String, RuntimeEntry>,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RuntimeEntry {
    Directory,
    File { downloads: Raw },
}
#[derive(Deserialize)]
struct Raw {
    raw: Source,
}

#[derive(Debug)]
pub struct Plan {
    pub version: Version,
    pub files: Vec<File>,
    pub classpath: Vec<PathBuf>,
    pub game_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub asset_id: String,
    pub log_argument: Option<String>,
    pub java: PathBuf,
    pub java_source: java::Source,
    pub runtime_count: usize,
}
impl Plan {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.source.size).sum()
    }
}

// Last matching rule wins. Optional game features such as demo and Quick Play are off.
pub fn allowed(rules: Option<&Value>) -> Result<bool> {
    let Some(value) = rules else { return Ok(true) };
    let mut allow = false;
    for rule in value.as_array().context("Неверные правила запуска")? {
        let os = &rule["os"];
        if os.get("name").is_some_and(|s| s != "windows")
            || os
                .get("arch")
                .is_some_and(|a| a != "x86_64" && a != "amd64")
            || os.get("version").is_some()
            || rule["features"]
                .as_object()
                .is_some_and(|f| f.values().any(|v| v != false))
        {
            continue;
        }
        allow = rule["action"] == "allow";
    }
    Ok(allow)
}

type RuntimeIndex = BTreeMap<String, BTreeMap<String, Vec<Runtime>>>;

// One instance per successful catalog refresh. Only the Java index is shared
// in memory. Paths and Java selection are resolved again for each plan.
pub struct Catalog {
    http: Client,
    root: PathBuf,
    runtimes: tokio::sync::OnceCell<RuntimeIndex>,
}

impl Catalog {
    pub fn new(http: &Client, root: &Path) -> Self {
        Self {
            http: http.clone(),
            root: root.into(),
            runtimes: Default::default(),
        }
    }

    pub async fn java_files(&self, java: &Java) -> Result<(PathBuf, Vec<File>)> {
        let root = &self.root;
        let runtimes = self
            .runtimes
            .get_or_try_init(|| download::json(&self.http, RUNTIMES, None))
            .await?;
        let src = &runtimes
            .get("windows-x64")
            .and_then(|system| system.get(&java.component))
            .and_then(|list| list.first())
            .context("Нет подходящей Java для Windows x64")?
            .manifest;
        let manifest: RuntimeFiles =
            download::json(&self.http, &src.url, Some((root, &src.sha1))).await?;
        let dir = root
            .join("runtime")
            .join(relative(&java.component)?)
            .join(&src.sha1);
        let mut files = Vec::new();
        for (name, entry) in manifest.files {
            if let RuntimeEntry::File { downloads } = entry {
                files.push(File {
                    path: dir.join(relative(&name)?),
                    source: downloads.raw,
                });
            }
        }
        let java = dir.join("bin/java.exe");
        ensure!(
            files.iter().any(|f| f.path == java),
            "В среде Java нет java.exe"
        );
        Ok((java, files))
    }

    pub async fn version_info(&self, release: &Release) -> Result<Version> {
        ensure!(release.supported(), "Выберите официальный выпуск от 1.19");
        let version: Version =
            download::json(&self.http, &release.url, Some((&self.root, &release.sha1)))
                .await
                .context("Не удалось получить описание версии")?;
        ensure!(version.id == release.id, "Неверная версия в манифесте");
        Ok(version)
    }

    pub async fn prepare(&self, release: &Release, prefs: &Settings) -> Result<Plan> {
        self.prepare_with_java(release, prefs, true).await
    }

    pub(crate) async fn prepare_with_java(
        &self,
        release: &Release,
        prefs: &Settings,
        search_system: bool,
    ) -> Result<Plan> {
        let root = &self.root;
        let mut version = self.version_info(release).await?;
        let java_path = prefs.java_for(version.java_version.major_version);
        let src = &version.asset_index.file;
        let ((java, mut files, java_source), assets) = tokio::try_join!(
            async {
                // Selecting a MineRust runtime must keep manifest verification and
                // follow Mojang's latest runtime for this component after an update.
                if !java_path.is_empty() && !Path::new(java_path).starts_with(root.join("runtime"))
                {
                    return Ok((PathBuf::from(java_path), vec![], java::Source::Manual));
                }
                let found = if search_system && java_path.is_empty() {
                    java::discover(version.java_version.major_version).await
                } else {
                    java::Discovery::default()
                };
                if let Some((exe, version)) = found.selected {
                    return Ok((exe, vec![], java::Source::System(version)));
                }
                let (exe, files) = self.java_files(&version.java_version).await?;
                let present = tokio::fs::metadata(&exe)
                    .await
                    .is_ok_and(|m| m.is_file() && m.len() > 0);
                Ok((
                    exe,
                    files,
                    java::Source::Managed {
                        present,
                        other: found.other,
                    },
                ))
            },
            download::json::<Assets>(&self.http, &src.url, Some((root, &src.sha1)))
        )?;
        let runtime_count = files.len();
        let cache = root.join("cache");
        let version_dir = root.join("versions").join(&release.id);
        let assets_dir = cache.join("assets");
        let mut classpath = Vec::new();
        for lib in version.libraries.drain(..) {
            if !allowed(lib.rules.as_ref())? {
                continue;
            }
            ensure!(
                lib.natives.is_none(),
                "Устаревший формат нативных библиотек"
            );
            let a = lib.downloads.artifact.context("Отсутствует библиотека")?;
            if a.path.contains("-natives-windows-arm64") || a.path.contains("-natives-windows-x86.")
            {
                continue;
            }
            let path = cache.join("libraries").join(relative(&a.path)?);
            classpath.push(path.clone());
            files.push(File {
                path,
                source: a.file,
            });
        }
        let client = version_dir.join("client.jar");
        classpath.push(client.clone());
        files.push(File {
            path: client,
            source: version.downloads.client.clone(),
        });
        let log_argument = if let Some(log) = version.logging.take() {
            let path = cache
                .join("log_configs")
                .join(relative(&log.client.file.id)?);
            let arg = log
                .client
                .argument
                .replace("${path}", &path.to_string_lossy());
            files.push(File {
                path,
                source: log.client.file.file,
            });
            Some(arg)
        } else {
            None
        };
        let asset_id = relative(&version.asset_index.id)?.to_owned();
        files.push(File {
            path: assets_dir.join("indexes").join(format!("{asset_id}.json")),
            source: src.clone(),
        });
        let mut seen = HashSet::new();
        for asset in assets.objects.into_values() {
            let hash = asset.hash;
            ensure!(hash_ok(&hash), "Некорректный индекс ресурсов");
            if !seen.insert(hash.clone()) {
                continue;
            }
            let name = format!("{}/{}", &hash[..2], hash);
            files.push(File {
                path: assets_dir.join("objects").join(&name),
                source: Source {
                    url: format!("https://resources.download.minecraft.net/{name}"),
                    sha1: hash,
                    size: asset.size,
                },
            });
        }
        Ok(Plan {
            version,
            files,
            classpath,
            game_dir: version_dir.join("game"),
            assets_dir,
            asset_id,
            log_argument,
            java,
            java_source,
            runtime_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    #[ignore = "Times official metadata only, without downloading Java or Minecraft"]
    async fn time_release_preparation() -> Result<()> {
        let root = tempfile::tempdir()?;
        let http = download::client()?;
        let versions = releases(&http).await?;
        let catalog = Catalog::new(&http, root.path());
        let prefs = Settings::default();
        for id in ["1.21.1", "1.20.1"].into_iter().cycle().take(6) {
            let release = versions.iter().find(|r| r.id == id).unwrap();
            let start = std::time::Instant::now();
            let plan = catalog.prepare_with_java(release, &prefs, false).await?;
            println!("{id}: {:?} ({} files)", start.elapsed(), plan.files.len());
            assert_eq!(plan.version.id, id);
        }
        // A new session must obtain both live indexes again, even though
        // the immutable manifests remain available on disk.
        let start = std::time::Instant::now();
        let http = download::client()?;
        let restarted = Catalog::new(&http, root.path());
        let versions = releases(&http).await?;
        let release = versions.iter().find(|r| r.id == "1.21.1").unwrap();
        let plan = restarted.prepare_with_java(release, &prefs, false).await?;
        println!("New session including indexes: {:?}", start.elapsed());
        assert_eq!(plan.version.id, "1.21.1");
        assert!(!root.path().join("versions").exists());
        assert!(!root.path().join("runtime").exists());
        Ok(())
    }

    #[test]
    fn only_modern_vanilla_releases() {
        let mut v = Release {
            id: "1.21.1".into(),
            kind: "release".into(),
            sha1: "a".repeat(40),
            url: String::new(),
            released: String::new(),
        };
        assert!(v.supported());
        v.kind = "snapshot".into();
        assert!(!v.supported());
        v.kind = "release".into();
        for id in ["1.18.2", "../game", "1.21.1-modded", "1.21.1/.."] {
            v.id = id.into();
            assert!(!v.supported());
        }
        v.id = "26.4.1".into();
        assert!(v.supported());
    }
    #[test]
    fn rules_match_only_plain_windows_x64() {
        assert!(allowed(None).unwrap());
        for v in [
            json!([{"action":"allow","os":{"arch":"x86"}}]),
            json!([{"action":"allow","features":{"is_demo_user":true}}]),
            json!([{"action":"allow"},{"action":"disallow","os":{"name":"windows"}}]),
        ] {
            assert!(!allowed(Some(&v)).unwrap());
        }
        assert!(allowed(Some(&json!([{"action":"allow","os":{"name":"windows"}}]))).unwrap());
    }
}
