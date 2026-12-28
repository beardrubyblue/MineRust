use anyhow::{Context, Result, ensure};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: String,
    pub memory_gb: u32,
    pub java_path: String,
    #[serde(skip_serializing_if = "is_default_id")]
    pub client_id: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: "1.21.1".into(),
            memory_gb: 4,
            java_path: String::new(),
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
    pub fn load(root: &Path) -> Result<Self> {
        let mut config: Self = match std::fs::read_to_string(root.join("settings.toml")) {
            Ok(raw) => toml::from_str(&raw).context("Не удалось прочитать settings.toml")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(err.into()),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&mut self) -> Result<()> {
        self.validate_with_id(BUNDLED_ID)
    }

    fn validate_with_id(&mut self, bundled: &str) -> Result<()> {
        self.java_path = self.java_path.trim().trim_matches('"').to_owned();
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
        if !self.java_path.is_empty() {
            let path = Path::new(&self.java_path);
            ensure!(
                path.is_absolute()
                    && path
                        .file_name()
                        .is_some_and(|s| s.eq_ignore_ascii_case("java.exe")),
                "Укажите полный путь к java.exe или оставьте поле пустым"
            );
        }
        Ok(())
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        std::fs::create_dir_all(root)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(toml::to_string(self)?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(root.join("settings.toml"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
