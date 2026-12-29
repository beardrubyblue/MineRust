use super::{CURRENT, Update, folder, regular, staging};
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

// Keep the identity observed at GUI startup. A second launcher window must
// not roll back a newer installation after the first window has updated it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launcher {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

const BACKUP: &str = ".minerust-rollback";
const PAYLOAD: &str = "MineRust.exe";

impl Launcher {
    pub fn current() -> Result<Self> {
        Self::at(std::env::current_exe()?)
    }

    pub(super) fn at(path: PathBuf) -> Result<Self> {
        let meta = regular(&path)?.context("Лаунчер не найден")?;
        Ok(Self {
            path,
            size: meta.len(),
            modified: meta.modified()?,
        })
    }

    pub fn restart(&self, root: &Path, update: &Update) -> Result<()> {
        ensure!(
            super::SUPPORTED && update.version > semver::Version::parse(CURRENT)?,
            "Недопустимая версия обновления"
        );
        let (dir, payload) = unpack(root, update)?;
        self.replace(&dir.path().join(PAYLOAD), &payload, probe, |exe| {
            let mut child = command(exe).arg("--after-update").spawn()?;
            // Catch immediate startup failures while the previous window
            // can still report an error and restore its own executable.
            std::thread::sleep(Duration::from_millis(800));
            ensure!(
                child.try_wait()?.is_none(),
                "Новый процесс сразу завершился"
            );
            Ok(())
        })
    }

    // Only the current executable is replaceable. No arbitrary path,
    // shell script, downloaded commands or privilege escalation.
    pub(super) fn replace(
        &self,
        source: &Path,
        update: &Update,
        validate: impl FnOnce(&Path, &semver::Version) -> Result<()>,
        launch: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let parent = self.path.parent().context("Нет папки лаунчера")?;
        let dir = parent.join(BACKUP);
        folder(&dir, true).context("Нет прав на папку лаунчера")?;
        let lock = dir.join("update.lock");
        regular(&lock)?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock)?;
        guard
            .try_lock()
            .context("Другой экземпляр уже обновляется")?;
        ensure!(
            Self::at(self.path.clone())? == *self,
            "Программа изменилась. Откройте её заново"
        );
        let backup = dir.join(self.path.file_name().context("Нет имени файла")?);
        regular(&backup)?;

        // Copy across volumes before touching the running exe. Hash the exact
        // bytes in the destination directory again, even for a resumed download.
        let mut staged = File::open(source)?.take(update.size + 1);
        let mut candidate = tempfile::Builder::new()
            .prefix(".minerust-")
            .suffix(".exe")
            .tempfile_in(parent)?;
        io::copy(&mut staged, candidate.as_file_mut())?;
        candidate.as_file().sync_all()?;
        let candidate = candidate.into_temp_path();
        {
            let _guard = update.verify(&candidate)?;
            validate(&candidate, &update.version)?;
        }

        // Windows allows renaming a running image on the same volume. Keep
        // the previous build in the dedicated directory for manual recovery.
        fs::rename(&self.path, &backup).context("Не удалось сохранить прежнюю версию")?;
        let result = candidate
            .persist_noclobber(&self.path)
            .map_err(anyhow::Error::from)
            .and_then(|_| {
                let _guard = update.verify(&self.path)?;
                launch(&self.path)
            });
        if let Err(reason) = result {
            fs::rename(&backup, &self.path)
                .context("Прежняя версия осталась в .minerust-rollback")?;
            return Err(reason).context("Восстановлена прежняя версия");
        }
        Ok(())
    }
}

// The same GitHub release asset is used by new players and the
// in-app updater. Never replace MineRust.exe with the setup wizard itself.
pub(super) fn unpack(root: &Path, update: &Update) -> Result<(tempfile::TempDir, Update)> {
    let staged = staging(root, false)?;
    let dir = tempfile::Builder::new()
        .prefix("unpack-")
        .tempdir_in(staged.parent().context("Нет папки обновлений")?)?;
    let setup = dir.path().join("setup.exe");
    {
        let mut source = File::open(staged)?.take(update.size + 1);
        let mut file = File::create_new(&setup)?;
        io::copy(&mut source, &mut file)?;
        file.sync_all()?;
    }
    // Keep the GitHub-verified installer read-locked while it extracts to an
    // empty directory. This mode never requests elevation or registers an app.
    let _guard = update.verify(&setup)?;
    run_checked(
        &setup,
        "--stage-update",
        &update.version,
        Duration::from_secs(60),
    )?;
    let path = dir.path().join(PAYLOAD);
    let receipt = dir.path().join("payload.sha256");
    ensure!(
        regular(&receipt)?.is_some_and(|m| m.len() == 64),
        "Нет суммы файла лаунчера"
    );
    let size = regular(&path)?
        .context("Установщик не вернул лаунчер")?
        .len();
    ensure!(
        (1..=super::MAX_SIZE).contains(&size),
        "Недопустимый размер лаунчера"
    );
    let payload = Update {
        sha256: super::parse_digest(&fs::read_to_string(receipt)?)?,
        size,
        ..update.clone()
    };
    payload.verify(&path)?;
    Ok((dir, payload))
}

fn command(exe: &Path) -> Command {
    let mut child = Command::new(exe);
    child
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    child
}

// A successful probe proves Windows can load this build and its embedded
// version agrees with the release tag. The real GUI starts only after the swap.
pub(super) fn probe(exe: &Path, version: &semver::Version) -> Result<()> {
    run_checked(exe, "--check-build", version, Duration::from_secs(10))
}

fn run_checked(
    exe: &Path,
    action: &str,
    version: &semver::Version,
    timeout: Duration,
) -> Result<()> {
    let mut child = command(exe).arg(action).arg(version.to_string()).spawn()?;
    let limit = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Сборка не соответствует выпуску");
            return Ok(());
        }
        if Instant::now() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Истекло время проверки сборки")
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
