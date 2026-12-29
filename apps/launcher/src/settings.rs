use crate::storage::{folder, regular, replace};
use anyhow::{Context, Result, ensure};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const FILE: &str = "settings.toml";
const BACKUP: &str = "settings.backup.toml";

fn read(root: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let path = root.join(name);
    if !folder(root, false)? {
        return Ok(None);
    }
    let Some(meta) = regular(&path)? else {
        return Ok(None);
    };
    ensure!(meta.len() <= 64 * 1024, "Файл настроек слишком большой");
    Ok(Some(std::fs::read(path)?))
}

// This is an application identifier, never a secret or a user credential.
const BUNDLED_ID: &str = match option_env!("MINERUST_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

fn app_id(raw: &str) -> Result<String> {
    let id = uuid::Uuid::parse_str(raw)
        .map_err(|_| anyhow::anyhow!("Нужен Application (client) ID в формате UUID"))?;
    ensure!(!id.is_nil(), "Укажите действительный Client ID");
    ensure!(
        id != uuid::uuid!("74658136-14ec-4630-ad9b-26e160ff0fc6"),
        "Это ID портала Microsoft. Нужен Application (client) ID приложения MineRust"
    );
    Ok(id.to_string())
}

fn is_default_id(id: &str) -> bool {
    id.is_empty() || app_id(BUNDLED_ID.trim()).is_ok_and(|bundled| id == bundled)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub version: String,
    pub memory_gb: u32,
    // Files from v0.1.1 already contain a user-visible manual limit.
    #[serde(default)]
    pub auto_memory: bool,
    // v0.1.2 stored a single path, sometimes without a known major.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub java_path: String,
    #[serde(skip_serializing)]
    pub java_major: Option<u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub java_paths: BTreeMap<String, String>,
    pub minimize_on_launch: bool,
    pub restore_on_exit: bool,
    pub close_to_tray: bool,
    pub remember_window: bool,
    #[serde(skip_serializing_if = "is_default_id")]
    pub client_id: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: "1.21.1".into(),
            memory_gb: 4,
            auto_memory: true,
            java_path: String::new(),
            java_major: None,
            java_paths: BTreeMap::new(),
            minimize_on_launch: false,
            restore_on_exit: true,
            close_to_tray: false,
            remember_window: true,
            client_id: String::new(),
        }
    }
}

pub fn data_root() -> Result<PathBuf> {
    Ok(BaseDirs::new()
        .context("Не найден локальный каталог пользователя")?
        .data_local_dir()
        .join("MineRust"))
}

impl Settings {
    // A legacy path with no readable metadata stays available for correction.
    pub fn java_for(&self, major: u32) -> &str {
        if let Some(path) = self.java_paths.get(&major.to_string()) {
            return path;
        }
        if self.java_major.is_some_and(|v| v != major) {
            return "";
        }
        &self.java_path
    }

    pub fn set_java(&mut self, major: u32, path: String) {
        self.java_path.clear();
        self.java_major = None;
        if path.is_empty() {
            self.java_paths.remove(&major.to_string());
        } else {
            self.java_paths.insert(major.to_string(), path);
        }
    }

    pub fn check_new_paths(&self, saved: &Self) -> Result<()> {
        for (major, path) in &self.java_paths {
            if saved.java_paths.get(major) != Some(path) {
                ensure!(
                    Path::new(path).is_file(),
                    "Java {major} · файл java.exe не найден"
                );
            }
        }
        Ok(())
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let raw = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
        ensure!(!raw.trim().is_empty(), "Пустой файл настроек");
        // TOML parser errors can include the entire offending line.
        let mut config: Self =
            toml::from_str(raw).map_err(|_| anyhow::anyhow!("Ошибка формата settings.toml"))?;
        config.validate()?;
        // v0.1.2 allowed typing a path without a major. Only read an existing
        // local runtime's metadata, never execute a binary during migration.
        if !config.java_path.is_empty()
            && !config.java_path.starts_with(r"\\")
            && !config.java_path.starts_with("//")
            && let Some(runtime) = crate::java::Runtime::read(
                PathBuf::from(&config.java_path),
                crate::java::Origin::External,
            )
        {
            config.bind_legacy_java(runtime.major);
        }
        Ok(config)
    }

    pub fn bind_legacy_java(&mut self, major: u32) {
        if !self.java_path.is_empty() {
            self.java_paths
                .entry(major.to_string())
                .or_insert_with(|| std::mem::take(&mut self.java_path));
            self.java_path.clear();
        }
    }

    fn defaults() -> Result<Self> {
        let mut config = Self::default();
        config.validate()?;
        Ok(config)
    }

    pub fn load(root: &Path) -> Result<Self> {
        match read(root, FILE)? {
            Some(raw) => Self::parse(&raw),
            None => Self::defaults(),
        }
    }

    // Opening the launcher must not replace a broken file or resurrect
    // a deleted profile. Only an explicit save can replace existing settings.
    pub fn recover(root: &Path) -> (Self, Option<&'static str>) {
        if let Ok(prefs) = Self::load(root) {
            return (prefs, None);
        }
        if let Ok(Some(bytes)) = read(root, BACKUP)
            && let Ok(prefs) = Self::parse(&bytes)
        {
            return (
                prefs,
                Some(
                    "Не удалось прочитать настройки. Загружена резервная копия. Проверьте и сохраните настройки.",
                ),
            );
        }
        (
            Self::defaults().unwrap_or_default(),
            Some(
                "Не удалось прочитать настройки. Используются исходные значения. Проверьте и сохраните настройки.",
            ),
        )
    }

    pub fn validate(&mut self) -> Result<()> {
        self.validate_with_id(BUNDLED_ID)
    }

    fn validate_with_id(&mut self, bundled: &str) -> Result<()> {
        ensure!(
            self.version.len() <= 24 && crate::catalog::supported_id(&self.version),
            "Недопустимый номер версии"
        );
        if let Some(major) = self.java_major.take() {
            self.bind_legacy_java(major);
        }
        for key in self.java_paths.keys() {
            ensure!(
                key.parse::<u32>()
                    .is_ok_and(|v| v > 0 && v.to_string() == *key),
                "Неверная версия в настройках Java"
            );
        }
        let local = self.client_id.trim();
        let id = if local.is_empty() {
            bundled.trim()
        } else {
            local
        };
        self.client_id = if id.is_empty() {
            String::new()
        } else {
            app_id(id)?
        };
        ensure!(
            (1..=16).contains(&self.memory_gb),
            "Укажите от 1 до 16 ГБ оперативной памяти"
        );
        for value in self
            .java_paths
            .values_mut()
            .chain(std::iter::once(&mut self.java_path))
        {
            *value = value.trim().trim_matches('"').to_owned();
            if value.is_empty() {
                continue;
            }
            let path = Path::new(value);
            ensure!(
                path.is_absolute()
                    && path
                        .file_name()
                        .is_some_and(|s| s.eq_ignore_ascii_case("java.exe")),
                "Укажите полный путь к java.exe или оставьте поле пустым"
            );
        }
        self.java_paths.retain(|_, value| !value.is_empty());
        Ok(())
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let mut next = self.clone();
        next.validate()?;
        let data = toml::to_string(&next)?;
        ensure!(data.len() <= 64 * 1024, "Настройки слишком большие");
        folder(root, true)?;
        match read(root, FILE)? {
            Some(raw) => match Self::parse(&raw) {
                Ok(previous) => replace(root, BACKUP, toml::to_string(&previous)?.as_bytes())?,
                Err(_) => {
                    // Retain the original bytes, even if they are not UTF-8.
                    let mut copy = tempfile::Builder::new()
                        .prefix("settings.invalid-")
                        .suffix(".toml")
                        .tempfile_in(root)?;
                    copy.write_all(&raw)?;
                    copy.as_file().sync_all()?;
                    copy.keep()
                        .context("Не удалось сохранить повреждённый файл настроек")?;
                    if read(root, BACKUP)?.is_none_or(|bytes| Self::parse(&bytes).is_err()) {
                        replace(root, BACKUP, data.as_bytes())?;
                    }
                }
            },
            None => replace(root, BACKUP, data.as_bytes())?,
        }
        replace(root, FILE, data.as_bytes()).context("Не удалось записать настройки")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_legacy_java_and_validates_each_saved_path() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("jdk-21/bin/java.exe");
        let legacy = format!("java_path = '{}'\njava_major = 21\n", path.display());
        let mut prefs = Settings::parse(legacy.as_bytes()).unwrap();
        assert_eq!(prefs.java_for(21), path.to_string_lossy());
        assert!(prefs.java_for(17).is_empty());
        prefs.set_java(17, "wrong".into());
        assert!(prefs.save(temp.path()).is_err());
        prefs.set_java(17, String::new());
        prefs.save(temp.path()).unwrap();
        let migrated = std::fs::read_to_string(temp.path().join(FILE)).unwrap();
        assert!(migrated.contains("[java_paths]") && !migrated.contains("java_major"));
        assert_eq!(Settings::load(temp.path()).unwrap(), prefs);
    }

    #[test]
    fn preview_download_preference_is_ignored_and_dropped_on_save() {
        let prefs = Settings::parse(b"memory_gb = 6\ndownload_mib = 1\n").unwrap();
        assert_eq!(prefs.memory_gb, 6);
        assert!(!toml::to_string(&prefs).unwrap().contains("download_mib"));
    }
    use std::fs;

    #[test]
    fn existing_heap_limit_is_preserved_and_window_preferences_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert!(Settings::load(root).unwrap().auto_memory);
        fs::write(root.join(FILE), "memory_gb = 7\nversion = \"1.20.1\"").unwrap();
        let mut prefs = Settings::load(root).unwrap();
        assert!(!prefs.auto_memory);
        assert_eq!(prefs.memory_gb, 7);
        assert!(
            !prefs.close_to_tray
                && !prefs.minimize_on_launch
                && prefs.restore_on_exit
                && prefs.remember_window
        );
        prefs.auto_memory = true;
        prefs.remember_window = false;
        prefs.minimize_on_launch = true;
        prefs.restore_on_exit = false;
        prefs.close_to_tray = true;
        prefs.save(root).unwrap();
        assert_eq!(Settings::load(root).unwrap(), prefs);
    }

    #[test]
    fn damaged_preferences_recover_previous_values_and_preserve_original_on_save() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut prefs = Settings::load(root).unwrap();
        prefs.memory_gb = 6;
        prefs.save(root).unwrap();
        prefs.memory_gb = 9;
        prefs.save(root).unwrap();
        let broken = b"\xff\x01test";
        fs::write(root.join(FILE), broken).unwrap();
        let (mut restored, warning) = Settings::recover(root);
        assert!(warning.unwrap().contains("резервная"));
        assert_eq!(restored.memory_gb, 6);
        assert_eq!(fs::read(root.join(FILE)).unwrap(), broken);
        restored.memory_gb = 8;
        restored.save(root).unwrap();
        let copy = fs::read_dir(root)
            .unwrap()
            .flatten()
            .find(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("settings.invalid-")
            })
            .unwrap();
        assert_eq!(fs::read(copy.path()).unwrap(), broken);
        let (saved, warning) = Settings::recover(root);
        assert!(warning.is_none());
        assert_eq!(saved.memory_gb, 8);
        assert_eq!(
            Settings::parse(&fs::read(root.join(BACKUP)).unwrap())
                .unwrap()
                .memory_gb,
            6
        );
    }

    #[test]
    fn bad_or_missing_backup_uses_validated_defaults_without_echoing_file_contents() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(BACKUP), "memory_gb=99").unwrap();
        for invalid in ["", "memory_gb=0", "version='../bad'", "private-marker = ["] {
            fs::write(root.join(FILE), invalid).unwrap();
            let (default, warning) = Settings::recover(root);
            assert!(!warning.unwrap().contains("private-marker"));
            assert_eq!(default.client_id, Settings::defaults().unwrap().client_id);
            assert_eq!(default.version, "1.21.1");
            assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), invalid);
            assert!(!format!("{:#}", Settings::load(root).unwrap_err()).contains("private-marker"));
        }
        fs::remove_file(root.join(FILE)).unwrap();
        fs::write(root.join(BACKUP), "memory_gb=8").unwrap();
        let (new, warning) = Settings::recover(root);
        assert!(warning.is_none());
        assert_eq!(new.memory_gb, 4);
    }

    #[test]
    fn saving_recovered_defaults_rebuilds_an_unusable_backup() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join(FILE), b"\xff").unwrap();
        fs::write(root.join(BACKUP), "memory_gb = 0").unwrap();
        let (mut prefs, warning) = Settings::recover(root);
        assert!(warning.is_some());
        prefs.memory_gb = 6;
        prefs.save(root).unwrap();
        fs::write(root.join(FILE), b"\xff").unwrap();
        let (recovered, warning) = Settings::recover(root);
        assert_eq!(recovered.memory_gb, 6);
        assert!(warning.unwrap().contains("резервная"));
    }

    #[test]
    fn refusing_a_bad_save_does_not_change_active_preferences() {
        let root = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.save(root.path()).unwrap();
        settings.memory_gb = 0;
        assert!(settings.save(root.path()).is_err());
        assert_eq!(Settings::load(root.path()).unwrap().memory_gb, 4);
        settings.memory_gb = 5;
        fs::remove_file(root.path().join(BACKUP)).unwrap();
        fs::create_dir(root.path().join(BACKUP)).unwrap();
        assert!(settings.save(root.path()).is_err());
        assert_eq!(Settings::load(root.path()).unwrap().memory_gb, 4);
    }

    #[test]
    fn build_id_applies_to_fresh_and_existing_installations_without_becoming_an_override() {
        let dir = tempfile::tempdir().unwrap();
        let expected = app_id(BUNDLED_ID.trim()).unwrap_or_default();
        let fresh = Settings::load(dir.path()).unwrap();
        assert_eq!(fresh.client_id, expected);
        std::fs::write(
            dir.path().join("settings.toml"),
            "client_id = \"\"\nmemory_gb = 6\n",
        )
        .unwrap();
        let existing = Settings::load(dir.path()).unwrap();
        assert_eq!(existing.client_id, expected);
        assert_eq!(existing.memory_gb, 6);
        existing.save(dir.path()).unwrap();
        let saved = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert!(!saved.contains("client_id"));
    }

    #[test]
    fn uses_build_id_unless_the_owner_specifies_an_override() {
        let mut prefs = Settings::default();
        let bundled = "00000000-0000-4000-8000-000000000001";
        let local = "00000000-0000-4000-8000-000000000002";
        prefs.validate_with_id(bundled).unwrap();
        assert_eq!(prefs.client_id, bundled);
        prefs.client_id = format!("  {local}  ");
        prefs.validate_with_id(bundled).unwrap();
        assert_eq!(prefs.client_id, local);
        prefs.client_id.clear();
        prefs.validate_with_id(bundled).unwrap();
        assert_eq!(prefs.client_id, bundled);
        prefs.client_id = "74658136-14EC-4630-AD9B-26E160FF0FC6".into();
        assert!(prefs.validate_with_id(bundled).is_err());
    }

    #[test]
    fn keeps_only_preferences_at_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Settings::load(dir.path()).unwrap();
        c.save(dir.path()).unwrap();
        c.version = "1.20.1".into();
        c.memory_gb = 6;
        c.save(dir.path()).unwrap();
        let loaded = Settings::load(dir.path()).unwrap();
        assert_eq!(loaded.version, "1.20.1");
        assert_eq!(loaded.memory_gb, 6);
        c.client_id = "invalid".into();
        assert!(c.validate().is_err());
    }
}
