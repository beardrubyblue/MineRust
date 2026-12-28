use anyhow::{Context, Result, ensure};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: String,
    pub memory_gb: u32,
    pub java_path: String,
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
        match std::fs::read_to_string(root.join("settings.toml")) {
            Ok(raw) => {
                let mut config: Self =
                    toml::from_str(&raw).context("Не удалось прочитать settings.toml")?;
                config.validate()?;
                Ok(config)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn validate(&mut self) -> Result<()> {
        self.java_path = self.java_path.trim().trim_matches('"').to_owned();
        self.client_id = self.client_id.trim().to_owned();
        ensure!(
            (1..=16).contains(&self.memory_gb),
            "Укажите от 1 до 16 ГБ оперативной памяти"
        );
        if !self.client_id.is_empty() {
            let id = uuid::Uuid::parse_str(&self.client_id)
                .context("Нужен Application (client) ID в формате UUID")?;
            ensure!(!id.is_nil(), "Укажите действительный Client ID");
            self.client_id = id.to_string();
        }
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
