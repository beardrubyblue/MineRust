//! GUI-only crash checkpoint. Single-instance ownership spans open through clear.
//! Download state remains in the per-version installation records.
use super::{App, Message};
use crate::storage;
use anyhow::Result;
use iced::Task;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Child;
#[cfg(windows)]
use {super::Job, crate::game};

const FILE: &str = "session.json";

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
enum Session {
    Open,
    #[cfg(windows)]
    Playing {
        version: String,
        pid: u32,
        created: u64,
    },
}

fn read(root: &Path) -> Result<Option<Session>> {
    let Some(bytes) = storage::read_limited(root, FILE, 512)? else {
        return Ok(None);
    };
    let session = serde_json::from_slice(&bytes)?;
    #[cfg(windows)]
    if let Session::Playing {
        version,
        pid,
        created,
    } = &session
    {
        anyhow::ensure!(
            *pid != 0
                && *created != 0
                && version.len() <= 32
                && crate::catalog::supported_id(version)
        );
    }
    Ok(Some(session))
}

fn save(root: &Path, state: Session) -> Result<()> {
    storage::folder(root, true)?;
    storage::replace(root, FILE, &serde_json::to_vec(&state)?)
}

#[cfg(windows)]
pub(super) fn identity(root: &Path, expected: &str) -> Result<(u32, u64)> {
    let Some(Session::Playing {
        version,
        pid,
        created,
    }) = read(root)?
    else {
        anyhow::bail!("missing game checkpoint");
    };
    anyhow::ensure!(version == expected);
    Ok((pid, created))
}

#[cfg(windows)]
pub(crate) fn matches_game(root: &Path, expected: (u32, u64)) -> bool {
    matches!(read(root), Ok(Some(Session::Playing { pid, created, .. })) if (pid, created) == expected)
}

pub(super) fn clear(root: &Path) -> Result<()> {
    // A surviving game still needs its checkpoint if the GUI exits early.
    if matches!(read(root)?, Some(Session::Open)) {
        std::fs::remove_file(root.join(FILE))?;
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn record_game(root: &Path, version: String, child: &Child) -> Result<()> {
    use anyhow::Context;
    anyhow::ensure!(version.len() <= 32 && crate::catalog::supported_id(&version));
    let pid = child.id().context("missing game process")?;
    let created = process::created(child.raw_handle().context("missing game handle")?)?;
    save(
        root,
        Session::Playing {
            version,
            pid,
            created,
        },
    )
}

#[cfg(not(windows))]
pub(super) fn record_game(_: &Path, _: String, _: &Child) -> Result<()> {
    Ok(())
}

impl App {
    pub(super) fn mark_open(&mut self) {
        if save(&self.root, Session::Open).is_err() {
            self.journal.error("Не удалось сохранить состояние сеанса");
        }
    }

    pub(super) fn start_services(&mut self) -> Task<Message> {
        let mut tasks = vec![self.load(), self.scan_library()];
        if self.settings_warning.is_none() && !self.prefs.client_id.is_empty() {
            tasks.push(self.sign_in(false, None));
        }
        Task::batch(tasks)
    }

    pub(super) fn begin_session(&mut self) -> Task<Message> {
        self.track_session = true;
        let note = match read(&self.root) {
            Ok(None) => None,
            Ok(Some(Session::Open)) => Some("Предыдущий сеанс MineRust завершился неожиданно"),
            Err(_) => {
                Some("Не удалось прочитать состояние прошлого сеанса. Проверьте, закрыта ли игра")
            }
            #[cfg(windows)]
            Ok(Some(Session::Playing {
                version,
                pid,
                created,
            })) => {
                let handle = process::find(pid, created);
                let watching = super::watch::active(&self.root, &version);
                if handle.is_some() || watching {
                    // Do not change settings or launch a second copy, even when the version lock is busy.
                    let lease = (!watching)
                        .then(|| super::Lease::existing(&self.root, &version).ok())
                        .flatten();
                    if lease.is_none() && !watching {
                        self.journal
                            .error("Не удалось заблокировать папку открытой игры");
                    }
                    self.job = Some(Job::Game);
                    self.job_id += 1;
                    self.loading = false;
                    self.recovered_version = Some(version.clone());
                    let root = self.root.clone();
                    crate::desktop::playing(true);
                    self.journal
                        .info("Восстановлено наблюдение за игрой из прошлого сеанса");
                    let id = self.job_id;
                    return Task::perform(
                        async move {
                            let outcome = match handle {
                                Some(handle) => process::wait(handle).await,
                                None => Err(game::Failure::Wait),
                            };
                            drop(lease);
                            super::watch::completed(&root, &version, pid, created)
                                .await
                                .unwrap_or(outcome)
                        },
                        move |outcome| Message::Exited(id, outcome),
                    );
                }
                if let Some(outcome) = super::watch::outcome(&self.root, &version, pid, created) {
                    self.recovered_version = Some(version);
                    return self.game_exited(outcome);
                }
                Some("Сеанс прервался. Процесс игры не найден. Проверьте, закрыта ли игра")
            }
        };
        self.mark_open();
        let startup = self.start_services();
        if let Some(note) = note {
            self.recovery_pending = true;
            self.journal.info(note);
            self.notice = Some(note.into());
        }
        startup
    }
}

#[cfg(windows)]
mod process {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
    use windows_sys::Win32::{
        Foundation::{FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{
            GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, WaitForSingleObject,
        },
    };

    pub(super) fn created(handle: RawHandle) -> Result<u64> {
        let mut start = FILETIME::default();
        let mut end = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // The caller owns the handle until this synchronous query returns.
        if unsafe { GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
    }

    pub(super) fn find(pid: u32, expected: u64) -> Option<OwnedHandle> {
        if pid == std::process::id() {
            return None;
        }
        // A checkpoint is untrusted. Never request termination or memory access.
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return None;
        }
        // OpenProcess gave us a new handle, now closed on every return path.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        (created(raw).ok()? == expected && unsafe { WaitForSingleObject(raw, 0) } == WAIT_TIMEOUT)
            .then_some(handle)
    }

    pub(super) async fn wait(handle: OwnedHandle) -> Result<(), game::Failure> {
        // A manually reopened window can close again before Java exits.
        // Don't pin the async runtime in a blocking task on shutdown.
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("game-exit".into())
            .spawn(move || {
                let mut code = 0;
                // SAFETY: this thread owns the same process handle for both calls.
                if unsafe { WaitForSingleObject(handle.as_raw_handle(), u32::MAX) } == WAIT_OBJECT_0
                    && unsafe { GetExitCodeProcess(handle.as_raw_handle(), &mut code) } != 0
                {
                    let _ = tx.send(code);
                }
            })
            .map_err(|_| game::Failure::Wait)?;
        match rx.await.map_err(|_| game::Failure::Wait)? {
            0 => Ok(()),
            code => Err(game::Failure::Exit {
                code: Some(code as i32),
                cause: Default::default(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{Page, tests::run_task},
        download,
        installations::{Lease, State, tests::plan},
    };
    use std::fs;

    const VERSION: &str = "1.21.1";

    fn launcher(root: &Path) -> App {
        let mut app = App::new(root.to_owned(), download::client().unwrap());
        app.prefs.client_id.clear();
        app
    }

    #[test]
    fn only_unclean_shutdown_shows_recovery_and_invalid_files_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut first = launcher(root);
        drop(first.begin_session());
        assert_eq!(read(root).unwrap(), Some(Session::Open));
        assert!(first.notice.is_none());
        clear(root).unwrap();
        let mut second = launcher(root);
        drop(second.begin_session());
        assert!(!second.recovery_pending);
        drop(second);
        let mut after_crash = launcher(root);
        drop(after_crash.begin_session());
        assert!(after_crash.recovery_pending && after_crash.notice.is_some());
        assert!(after_crash.job.is_none());
        for corrupt in [
            b"invalid".to_vec(),
            vec![b' '; 2048],
            br#"{"Playing":{"version":"../world","pid":12,"created":5}}"#.to_vec(),
        ] {
            fs::write(root.join(FILE), corrupt).unwrap();
            assert!(read(root).is_err());
            let mut app = launcher(root);
            drop(app.begin_session());
            assert!(app.job.is_none());
            assert_eq!(read(root).unwrap(), Some(Session::Open));
        }
        clear(root).unwrap();
        assert_eq!(read(root).unwrap(), None);
    }

    #[tokio::test]
    async fn interrupted_download_returns_to_versions_and_never_auto_launches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let plan = plan(root, VERSION);
        Lease::install(root, VERSION).unwrap().begin(&plan).unwrap();
        let worlds = plan.game_dir.join("saves").join("local");
        fs::create_dir_all(&worlds).unwrap();
        let data = worlds.join("level.dat");
        fs::write(&data, b"preserve").unwrap();
        save(root, Session::Open).unwrap();
        let mut app = launcher(root);
        drop(app.begin_session());
        let scan = app.scan_library();
        run_task(&mut app, scan).await;
        assert_eq!(app.page, Page::Library);
        assert!(app.job.is_none());
        assert!(app.notice.as_ref().unwrap().contains("Продолжить"));
        assert_eq!(app.library.find(VERSION).unwrap().state, State::Interrupted);
        assert_eq!(fs::read(data).unwrap(), b"preserve");
        app.page = Page::Home;
        let scan = app.scan_library();
        run_task(&mut app, scan).await;
        assert_eq!(app.page, Page::Home);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn reports_an_error_if_the_recovered_process_crashes() {
        let (mut child, _release) = game::waiting_child();
        let actual = process::created(child.raw_handle().unwrap()).unwrap();
        let handle = process::find(child.id().unwrap(), actual).unwrap();
        child.start_kill().unwrap();
        let code = child.wait().await.unwrap().code();
        assert_ne!(code, Some(0));
        assert_eq!(
            process::wait(handle).await,
            Err(game::Failure::Exit {
                code,
                cause: game::Cause::Unknown
            })
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn attaches_read_only_to_the_same_live_process_and_releases_the_version_on_exit() {
        use futures_util::StreamExt;
        use iced_runtime::{Action, task};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (mut child, release) = game::waiting_child();
        let pid = child.id().unwrap();
        let stamp = process::created(child.raw_handle().unwrap()).unwrap();
        assert!(process::find(pid, stamp + 1).is_none());
        let lease = Lease::install(root, VERSION).unwrap();
        record_game(root, VERSION.into(), &child).unwrap();
        drop(lease);
        clear(root).unwrap();
        assert_eq!(
            read(root).unwrap(),
            Some(Session::Playing {
                version: VERSION.into(),
                pid,
                created: stamp
            })
        );
        let mut app = launcher(root);
        let job = app.begin_session();
        assert_eq!(app.job, Some(Job::Game));
        assert_eq!(app.recovered_version.as_deref(), Some(VERSION));
        assert!(Lease::install(root, VERSION).is_err());
        assert_eq!(app.update(Message::Play).units(), 0);
        assert_eq!(app.update(Message::InstallVersion).units(), 0);
        assert!(!app.can_restart());
        assert!(child.try_wait().unwrap().is_none());
        assert!(matches!(read(root).unwrap(), Some(Session::Playing { .. })));
        drop(release);
        assert!(child.wait().await.unwrap().success());
        let mut messages = task::into_stream(job).unwrap();
        let Some(Action::Output(exited @ Message::Exited(_, Ok(())))) = messages.next().await
        else {
            panic!("missing exit event")
        };
        drop(app.update(exited));
        assert!(app.job.is_none() && app.recovered_version.is_none() && app.loading);
        assert_eq!(read(root).unwrap(), Some(Session::Open));
        assert!(Lease::install(root, VERSION).is_ok());
        // A crash between exit and checkpoint refresh must not wedge the launcher.
        save(
            root,
            Session::Playing {
                version: VERSION.into(),
                pid,
                created: stamp,
            },
        )
        .unwrap();
        let mut next = launcher(root);
        drop(next.begin_session());
        assert!(next.job.is_none() && next.recovered_version.is_none() && next.recovery_pending);
        assert_eq!(read(root).unwrap(), Some(Session::Open));
    }
}
