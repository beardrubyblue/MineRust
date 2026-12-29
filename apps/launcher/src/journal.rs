//! Only fixed phrases and typed, validated values enter the journal. Never accept
//! a raw error string, a command line, an account or text read from a child.
use crate::{
    catalog,
    game::Failure,
    storage::{folder, regular},
};
use anyhow::{Result, ensure};
use chrono::{DateTime, Local};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_ROWS: usize = 100;
const MAX_BYTES: u64 = 128 * 1024;
const NAME: &str = "launcher.log";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Error,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Событие",
            Self::Success => "Готово",
            Self::Error => "Ошибка",
        }
    }
}

pub struct Row {
    pub time: DateTime<Local>,
    pub level: Level,
    pub message: String,
}

impl Row {
    fn line(&self) -> String {
        format!(
            "{}  [{}]  {}\n",
            self.time.format("%Y-%m-%d %H:%M:%S"),
            self.level.label(),
            self.message
        )
    }
}

#[derive(Default)]
pub struct Journal {
    root: Option<PathBuf>,
    pub rows: VecDeque<Row>,
    pub file_ready: bool,
}

impl Journal {
    pub fn enable(&mut self, root: &Path) {
        self.root = Some(root.into());
        self.info(concat!("MineRust ", env!("CARGO_PKG_VERSION"), " запущен"));
    }

    fn push(&mut self, level: Level, message: String) {
        let row = Row {
            time: Local::now(),
            level,
            message,
        };
        if let Some(root) = &self.root {
            self.file_ready = append(root, &row.line()).is_ok();
        }
        if self.rows.len() == MAX_ROWS {
            self.rows.pop_front();
        }
        self.rows.push_back(row);
    }

    pub fn info(&mut self, text: &'static str) {
        self.push(Level::Info, text.into())
    }
    pub fn success(&mut self, text: &'static str) {
        self.push(Level::Success, text.into())
    }
    pub fn error(&mut self, text: &'static str) {
        self.push(Level::Error, text.into())
    }
    pub fn failure(&mut self, failure: Failure) {
        self.push(Level::Error, failure.to_string())
    }

    pub fn download_problem(&mut self, problem: crate::download::Problem) {
        self.push(Level::Error, problem.to_string())
    }

    pub fn prepare(&mut self, id: &str, java: u32, memory_gb: u32) {
        if id.len() <= 24 && catalog::supported_id(id) {
            self.push(
                Level::Info,
                format!("Minecraft {id}  ·  Java {java} x64  ·  Лимит памяти {memory_gb} ГБ"),
            );
        }
    }

    pub fn report(&self) -> String {
        self.rows.iter().map(Row::line).collect()
    }

    pub fn file(&self) -> Result<PathBuf> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Журнал доступен в окне"))?;
        let dir = root.join("logs");
        let path = dir.join(NAME);
        ensure!(
            self.file_ready
                && folder(root, false)?
                && folder(&dir, false)?
                && regular(&path)?.is_some(),
            "Файл журнала недоступен"
        );
        Ok(path)
    }
}

// One short write per transition, never per file or progress tick. A read-only
// or full disk must not prevent starting the game or viewing this session.
fn append(root: &Path, line: &str) -> Result<()> {
    folder(root, true)?;
    let dir = root.join("logs");
    folder(&dir, true)?;
    let path = dir.join(NAME);
    if regular(&path)?.is_some_and(|file| file.len().saturating_add(line.len() as u64) > MAX_BYTES)
    {
        let previous = dir.join("launcher.previous.log");
        regular(&previous)?;
        fs::rename(&path, previous)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_report_and_rotated_log_contain_only_typed_data() {
        let root = tempfile::tempdir().unwrap();
        let mut log = Journal::default();
        log.enable(root.path());
        let path = log.file().unwrap();
        log.prepare("1.21.1\n--accessToken private-marker", 21, 4);
        log.prepare("1.21.1", 21, 4);
        log.failure(Failure::JavaArchitecture);
        let lines = fs::read_to_string(&path).unwrap();
        assert_eq!(lines, log.report());
        assert_eq!(lines.lines().count(), 3);
        assert!(lines.contains("1.21.1") && lines.contains("64-разрядная"));
        assert!(!lines.contains("private-marker"));
        for _ in 0..2 {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(MAX_BYTES)
                .unwrap();
            log.info("Проверка");
            let previous = path.with_file_name("launcher.previous.log");
            assert_eq!(fs::metadata(previous).unwrap().len(), MAX_BYTES);
            assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 1);
        }
        for _ in 0..MAX_ROWS {
            log.success("Готово");
        }
        assert_eq!(log.report().lines().count(), MAX_ROWS);
        assert!(!log.report().contains("Проверка"));
    }

    #[test]
    fn inaccessible_log_falls_back_to_memory_and_can_recover() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path().join("logs");
        fs::write(&logs, b"keep").unwrap();
        let mut log = Journal::default();
        log.enable(temp.path());
        log.failure(Failure::JavaMissing);
        assert!(log.file().is_err());
        assert!(log.report().contains("Java не найдена"));
        assert_eq!(fs::read(&logs).unwrap(), b"keep");
        fs::remove_file(logs).unwrap();
        log.info("Проверка");
        assert!(log.file().unwrap().is_file());
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_a_symlink_in_place_of_the_log() {
        let temp = tempfile::tempdir().unwrap();
        let mut log = Journal::default();
        log.enable(temp.path());
        let path = log.file().unwrap();
        let other = temp.path().join("other");
        fs::write(&other, b"keep").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&other, path).unwrap();
        assert!(log.file().is_err());
        log.info("Проверка");
        assert!(!log.file_ready);
        assert_eq!(fs::read(&other).unwrap(), b"keep");
    }
}
