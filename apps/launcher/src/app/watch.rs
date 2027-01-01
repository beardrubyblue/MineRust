//! Windows low-memory mode. The game is always launched by the normal GUI.
//! An acknowledged helper takes responsibility only once Java is responsive.
use super::{Lease, session};
use crate::{
    game::{self, Cause, Failure},
    installations, storage,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{PipeReader, PipeWriter, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Child, time::timeout};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

const IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/MineRustWatch.exe"));
const NAME: &str = "MineRustWatch.exe";

#[cfg(test)]
mod tests;

fn image(root: &Path) -> Result<(PathBuf, File)> {
    let dir = root.join("cache");
    storage::folder(&dir, true)?;
    let path = dir.join(NAME);
    let verify = || -> Result<File> {
        ensure!(storage::regular(&path)?.is_some_and(|m| m.len() == IMAGE.len() as u64));
        // No write or delete sharing between verification and CreateProcess.
        let mut file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)?;
        let mut bytes = vec![0; IMAGE.len()];
        file.read_exact(&mut bytes)?;
        ensure!(bytes == IMAGE);
        Ok(file)
    };
    let guard = match verify() {
        Ok(file) => file,
        Err(_) => {
            storage::replace(&dir, NAME, IMAGE)?;
            verify()?
        }
    };
    Ok((path, guard))
}

struct Watch {
    process: Child,
    control: PipeWriter,
    // Preserve a reader until transfer in case the helper dies during startup.
    reader: PipeReader,
    root: PathBuf,
    version: String,
    pid: u32,
    created: u64,
}

async fn connect(root: &Path, version: &str, lease: &Lease, reader: &PipeReader) -> Result<Watch> {
    let (pid, created) = session::identity(root, version)?;
    let (exe, guard) = image(root)?;
    lease.prepare_watch()?;
    let (signal, control) = std::io::pipe()?;
    let mut cmd = crate::background_command(&exe);
    cmd.current_dir(root)
        .arg(std::env::current_exe()?)
        .arg(version)
        .arg(pid.to_string())
        .arg(created.to_string())
        .stdin(signal)
        .stdout(std::process::Stdio::piped())
        .stderr(reader.try_clone()?);
    let mut process = tokio::process::Command::from(cmd).spawn()?;
    drop(guard);
    let mut ack = process
        .stdout
        .take()
        .context("missing game watcher acknowledgement")?;
    if !matches!(
        timeout(Duration::from_secs(4), ack.read_u8()).await,
        Ok(Ok(b'R'))
    ) {
        let _ = process.kill().await;
        anyhow::bail!("game watcher unavailable");
    }
    Ok(Watch {
        process,
        control,
        reader: reader.try_clone()?,
        root: root.into(),
        version: version.into(),
        pid,
        created,
    })
}

#[derive(Default)]
pub(super) struct Monitor {
    watcher: Option<Watch>,
    local: Option<tokio::sync::oneshot::Receiver<Cause>>,
}

impl Monitor {
    // When the helper cannot start, keep draining the same pipe locally.
    // No second Java process is launched, even on a failed handshake.
    fn local(&mut self, reader: PipeReader) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if std::thread::Builder::new()
            .name("game-output".into())
            .spawn(move || {
                let _ = tx.send(game::cause::drain(reader));
            })
            .is_ok()
        {
            self.local = Some(rx);
        }
    }

    pub(super) async fn prepare(
        &mut self,
        session: Option<&(PathBuf, String)>,
        lease: &Lease,
        reader: PipeReader,
    ) -> bool {
        if let Some((root, version)) = session
            && let Ok(watch) = connect(root, version, lease, &reader).await
        {
            self.watcher = Some(watch);
            true
        } else {
            self.local(reader);
            false
        }
    }

    pub(super) fn handoff(&mut self, restore: bool) -> bool {
        let Some(watch) = &mut self.watcher else {
            return false;
        };
        if matches!(watch.process.try_wait(), Ok(None))
            && watch
                .control
                .write_all(if restore { b"R" } else { b"H" })
                .is_ok()
        {
            return true;
        }
        let watch = self.watcher.take().unwrap();
        self.local(watch.reader);
        false
    }

    pub(super) async fn finish(self, result: Result<(), Failure>) -> Result<(), Failure> {
        if let Some(mut watch) = self.watcher {
            // Startup failed or was cancelled before a responsive window.
            drop(watch.control);
            if timeout(Duration::from_secs(2), watch.process.wait())
                .await
                .is_err()
            {
                let _ = watch.process.kill().await;
            }
            if matches!(result, Err(Failure::Exit { .. }))
                && let Some(record) = outcome(&watch.root, &watch.version, watch.pid, watch.created)
            {
                return record;
            }
        }
        if let (Err(Failure::Exit { code, .. }), Some(rx)) = (result, self.local)
            && let Ok(Ok(cause)) = timeout(Duration::from_secs(1), rx).await
        {
            return Err(Failure::Exit { code, cause });
        }
        result
    }
}

fn decode(data: &[u8], pid: u32, created: u64) -> Option<Result<(), Failure>> {
    use Cause::*;
    if data.len() != 17 || data[..12] != game::cause::record(pid, created, 0, Unknown)[..12] {
        return None;
    }
    let cause = [
        Unknown, Libraries, Version, Graphics, Access, Locked, Disk, Memory, Heap,
    ]
    .into_iter()
    .find(|c| *c as u8 == data[16])?;
    let code = i32::from_le_bytes(data[12..16].try_into().ok()?);
    Some(if code == 0 {
        Ok(())
    } else {
        Err(Failure::Exit {
            code: Some(code),
            cause,
        })
    })
}

pub(super) fn outcome(
    root: &Path,
    version: &str,
    pid: u32,
    created: u64,
) -> Option<Result<(), Failure>> {
    let dir = installations::directory(root, version, false).ok()?;
    let bytes = storage::read_limited(&dir, installations::WATCH, 17).ok()??;
    decode(&bytes, pid, created)
}

pub(super) fn active(root: &Path, version: &str) -> bool {
    let Ok(dir) = installations::directory(root, version, false) else {
        return false;
    };
    let path = dir.join(installations::WATCH);
    matches!(storage::regular(&path), Ok(Some(_)))
        && File::options()
            .write(true)
            .open(path)
            .is_ok_and(|f| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

// When a manually reopened window already exists, Java and the helper can
// signal in either order. Wait briefly for the bounded diagnostic record.
pub(super) async fn completed(
    root: &Path,
    version: &str,
    pid: u32,
    created: u64,
) -> Option<Result<(), Failure>> {
    for _ in 0..80 {
        if !active(root, version) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    outcome(root, version, pid, created)
}
