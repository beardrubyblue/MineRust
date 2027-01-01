use super::{App, Job, Message, Target, login::AfterLogin};
use crate::{
    catalog::Plan,
    download::{self, Progress},
    game,
    installations::Lease,
};
use anyhow::{Context, Result};
use iced::{Task, futures::SinkExt, window};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::process::Child;

type Installed = Result<Option<Arc<Lease>>, Arc<anyhow::Error>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prompt {
    Slow,
    Confirm,
    Stopping,
    StopFailed,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Choice {
    Wait,
    Ask,
    Stop,
}

#[derive(Default)]
pub(super) struct Startup {
    control: Option<tokio::sync::mpsc::Sender<game::Decision>>,
    pub prompt: Option<Prompt>,
}

impl Startup {
    pub fn choose(&mut self, choice: Choice) {
        use game::Decision;
        let (decision, next) = match (self.prompt, choice) {
            (Some(Prompt::Slow | Prompt::StopFailed), Choice::Ask) => {
                self.prompt = Some(Prompt::Confirm);
                return;
            }
            (Some(Prompt::Confirm), Choice::Stop) => (Decision::Stop, Some(Prompt::Stopping)),
            (Some(Prompt::Slow | Prompt::Confirm | Prompt::StopFailed), Choice::Wait) => {
                (Decision::Wait, None)
            }
            _ => return,
        };
        if let Some(tx) = &self.control
            && tx.try_send(decision).is_ok()
        {
            self.prompt = next;
        }
    }
}

pub(super) enum Hide {
    Minimize,
    #[cfg(windows)]
    Tray,
}

impl Hide {
    pub fn run(self, id: window::Id) -> Task<Message> {
        match self {
            Self::Minimize => window::minimize(id, true),
            #[cfg(windows)]
            Self::Tray => crate::desktop::to_tray(id).then(move |hidden| {
                if hidden {
                    Task::none()
                } else {
                    Task::done(Message::TrayFailed(id))
                }
            }),
        }
    }
}

fn restore(id: window::Id) -> Task<Message> {
    #[cfg(windows)]
    return crate::desktop::restore(id);
    #[cfg(not(windows))]
    window::minimize(id, false)
}

impl App {
    pub(super) fn hide_window(&mut self, id: window::Id, hide: Hide) -> Task<Message> {
        self.minimized = Some(id);
        if matches!(self.job, Some(Job::Starting | Job::Game)) {
            // Windows stops painting minimized windows. Let tiny-skia evict
            // the panorama in one last frame before hiding the surface.
            self.pending_hide = Some(hide);
            Task::none()
        } else {
            hide.run(id)
        }
    }

    pub(super) fn launch_progress(&mut self, event: game::Event) -> Task<Message> {
        match event {
            game::Event::Ready => {
                self.job = Some(Job::Game);
                self.startup = Startup::default();
                self.journal.success("Окно игры открыто и отвечает");
                // The verified catalog is sufficient to rebuild the download list on exit.
                if self.selected().is_some_and(|r| r.supported()) {
                    self.plan = None;
                    self.fallback = None;
                }
                self.progress = Progress::default();
                self.runtimes.stop();
                if self.prefs.minimize_on_launch
                    && self.minimized.is_none()
                    && let Some(id) = self.window
                {
                    return self.hide_window(id, Hide::Minimize);
                }
            }
            game::Event::Slow | game::Event::StopFailed => {
                self.startup.prompt = Some(if event == game::Event::Slow {
                    self.journal.info("Запуск затянулся. Ожидаем окно игры");
                    Prompt::Slow
                } else {
                    self.journal
                        .error("Не удалось остановить запуск. Наблюдение продолжается");
                    Prompt::StopFailed
                });
                self.pending_hide = None;
                if let Some(id) = self.minimized.take() {
                    return restore(id);
                }
            }
        }
        Task::none()
    }

    pub(super) fn game_exited(&mut self, result: Result<(), game::Failure>) -> Task<Message> {
        self.job = None;
        self.pending_hide = None;
        self.startup = Startup::default();
        #[cfg(windows)]
        crate::desktop::playing(false);
        let show = self.prefs.restore_on_exit || result.is_err();
        let recovered = self.recovered_version.take().is_some();
        if self.track_session {
            self.mark_open();
        }
        let resume = if recovered {
            self.start_services()
        } else if self.plan.is_none() && !self.loading {
            self.prepare()
        } else {
            Task::none()
        };
        match result {
            Ok(()) => {
                self.journal.success(if recovered {
                    "Игра из прошлого сеанса закрыта"
                } else {
                    "Игра закрыта штатно"
                });
                self.notice = Some("Игра закрыта".into());
            }
            Err(game::Failure::Stopped) => {
                self.journal.info("Запуск остановлен пользователем");
                self.notice = Some(game::Failure::Stopped.to_string());
            }
            Err(reason) => self.launch_failed(reason),
        }
        let window = self.minimized.take().or(self.window).filter(|_| show);
        Task::batch([window.map_or_else(Task::none, restore), resume])
    }

    pub(super) fn launch_failed(&mut self, reason: game::Failure) {
        self.journal.failure(reason);
        self.launch_error = Some(reason);
        self.error = Some(reason.to_string());
    }

    pub(super) fn install_failed(&mut self, error: &anyhow::Error, fallback: &'static str) {
        if let Some(reason) = error.downcast_ref::<game::Failure>() {
            self.launch_failed(*reason);
        } else if let Some(problem) = download::Problem::identify(error) {
            self.journal.download_problem(problem);
            self.error = Some(problem.to_string());
        } else {
            self.journal.error(fallback);
            self.error = Some(format!("{error:#}"));
        }
    }

    pub(super) fn install(&mut self, target: Target) -> Task<Message> {
        let Some(plan) = self.plan.clone() else {
            return Task::none();
        };
        if target != Target::Java
            && self
                .account
                .as_ref()
                .is_none_or(|account| account.needs_refresh())
        {
            return self.login_for(target);
        }
        self.memory = crate::memory::Memory::read();
        self.journal.prepare(
            &plan.version.id,
            plan.version.java_version.major_version,
            self.memory.limit(&self.prefs),
        );
        self.journal.info(match target {
            Target::Java => "Подготовка Java",
            Target::Install => "Проверка и установка игры",
            Target::Play => "Подготовка к запуску",
        });
        self.progress = Progress::default();
        let (http, root, progress) = (self.http.clone(), self.root.clone(), self.progress.clone());
        let id = self.job_id + 1;
        self.job(
            Job::Download(target),
            Task::perform(
                async move {
                    prepare(target, http, root, plan, progress)
                        .await
                        .map_err(Arc::new)
                },
                move |result| Message::Installed(id, result),
            ),
        )
    }

    pub(super) fn finish_install(&mut self, result: Installed) -> Result<Task<Message>> {
        self.abort = None;
        let job = self.job.take();
        self.library.checks.clear();
        self.verified_java = result
            .is_ok()
            .then(|| self.plan.as_ref().map(|plan| plan.java.clone()))
            .flatten();
        match (job, result) {
            (_, Err(error)) => {
                self.install_failed(
                    &error,
                    match self.progress.snapshot() {
                        download::Stage::Preparing => {
                            "Не удалось открыть папку версии. Возможно, она занята."
                        }
                        download::Stage::Checking { .. } => {
                            "Не удалось проверить файлы или свободное место"
                        }
                        download::Stage::Downloading { .. } => "Ошибка загрузки или записи файлов",
                        _ => "Не удалось завершить установку",
                    },
                );
            }
            (Some(Job::Download(Target::Java)), Ok(_)) => {
                self.journal.success("Java проверена и готова к запуску");
                self.notice = Some("Java проверена и готова к запуску".into());
                return Ok(Task::batch([self.scan_library(), self.scan_java(false)]));
            }
            (Some(Job::Download(Target::Install)), Ok(Some(_))) => {
                self.journal.success("Установка завершена без запуска игры");
                self.notice = Some(format!("Minecraft {} установлен", self.prefs.version));
            }
            (Some(Job::Download(Target::Play)), Ok(Some(lease))) => {
                let account = self.account.as_ref().context("Войдите в Microsoft")?;
                let launch = if account.needs_refresh() {
                    self.journal.info("Обновляем сессию перед запуском игры");
                    self.sign_in(false, Some(AfterLogin::Launch(lease)))
                } else {
                    self.launch_verified(lease)?
                };
                return Ok(Task::batch([launch, self.scan_library()]));
            }
            _ => {
                self.journal.error("Установка не завершена");
                self.error = Some("Установка не завершена".into());
            }
        }
        Ok(self.scan_library())
    }

    pub(super) fn launch_verified(&mut self, lease: Arc<Lease>) -> Result<Task<Message>> {
        let plan = self.plan.clone().context("Выберите версию")?;
        let account = self.account.clone().context("Войдите в Microsoft")?;
        let mut prefs = self.prefs.clone();
        // A large download or sign-in can take minutes. Re-evaluate the heap
        // at the actual launch without overwriting the user's manual setting.
        let previous = self.memory.limit(&prefs);
        self.memory = crate::memory::Memory::read();
        prefs.memory_gb = self.memory.limit(&prefs);
        if previous != prefs.memory_gb {
            self.journal.prepare(
                &plan.version.id,
                plan.version.java_version.major_version,
                prefs.memory_gb,
            );
        }
        Ok(self.start(lease, move |output| async move {
            game::start(&plan, &prefs, &account, output).await
        }))
    }

    // One non-cancellable task owns both the child and the lease. Never pass a
    // Command, an account, console bytes or the process handle through iced.
    pub(super) fn start<F: Future<Output = Result<Child, game::Failure>> + Send + 'static>(
        &mut self,
        lease: Arc<Lease>,
        spawn: impl FnOnce(Option<game::Output>) -> F + Send + 'static,
    ) -> Task<Message> {
        self.job_id += 1;
        let id = self.job_id;
        self.job = Some(Job::Starting);
        let (control, decisions) = tokio::sync::mpsc::channel(1);
        self.startup = Startup {
            control: Some(control),
            prompt: None,
        };
        let session = self
            .track_session
            .then(|| (self.root.clone(), self.prefs.version.clone()));
        #[cfg(windows)]
        let low_memory = session.is_some()
            && self.prefs.minimize_on_launch
            && self.prefs.release_memory
            && !self.updater.downloading();
        #[cfg(windows)]
        let restore = self.prefs.restore_on_exit;
        #[cfg(windows)]
        crate::desktop::playing(true);
        self.journal.success("Java и файлы игры проверены");
        self.journal.info("Запуск процесса игры");
        Task::stream(iced::stream::channel(6, async move |mut sender| {
            #[cfg(windows)]
            let (reader, writer) = if low_memory {
                std::io::pipe()
                    .and_then(|(reader, writer)| Ok((reader, (writer.try_clone()?, writer))))
                    .ok()
                    .unzip()
            } else {
                (None, None)
            };
            #[cfg(not(windows))]
            let writer = None;
            let result = match spawn(writer).await {
                Err(failure) => Err(failure),
                Ok(child) => {
                    let tracked = if let Some((root, version)) = &session
                        && super::session::record_game(root, version.clone(), &child).is_err()
                    {
                        let _ = sender.send(Message::TrackingFailed(id)).await;
                        None
                    } else {
                        session
                    };
                    #[cfg(not(windows))]
                    drop(tracked);
                    let _ = sender.send(Message::Spawned(id)).await;
                    #[cfg(windows)]
                    let mut watch = super::watch::Monitor::default();
                    #[cfg(windows)]
                    let available = match reader {
                        Some(reader) => watch.prepare(tracked.as_ref(), &lease, reader).await,
                        None => false,
                    };
                    #[cfg(windows)]
                    let mut handed_off = false;
                    let monitor = game::monitor(child, decisions, |event| {
                        #[cfg(windows)]
                        if event == game::Event::Ready && low_memory {
                            if available && watch.handoff(restore) {
                                handed_off = true;
                                let _ = sender.try_send(Message::HandedOff(id));
                                return;
                            }
                            let _ = sender.try_send(Message::WatchUnavailable(id));
                        }
                        let _ = sender.try_send(Message::LaunchProgress(id, event));
                    });
                    #[cfg(windows)]
                    {
                        let result = monitor.await;
                        if handed_off {
                            return;
                        }
                        watch.finish(result).await
                    }
                    #[cfg(not(windows))]
                    {
                        monitor.await
                    }
                }
            };
            drop(lease);
            let _ = sender.send(Message::Exited(id, result)).await;
        }))
    }
}

async fn prepare(
    target: Target,
    http: reqwest::Client,
    root: PathBuf,
    plan: Arc<Plan>,
    progress: Progress,
) -> Result<Option<Arc<Lease>>> {
    if target == Target::Java {
        download::install(
            &http,
            &root,
            &plan.files[..plan.runtime_count],
            progress.clone(),
        )
        .await?;
        progress.validating_java();
        game::check_java(&plan).await?;
        return Ok(None);
    }
    let dir = root.clone();
    let version = plan.version.id.clone();
    let lease =
        Arc::new(tokio::task::spawn_blocking(move || Lease::install(&dir, &version)).await??);
    download::install_with_java(
        &http,
        &root,
        &plan.files,
        plan.runtime_count,
        progress,
        async { Ok(game::check_java(&plan).await?) },
        async {
            let lease = lease.clone();
            let plan = plan.clone();
            tokio::task::spawn_blocking(move || lease.begin(&plan)).await?
        },
    )
    .await?;
    let lease = tokio::task::spawn_blocking(move || {
        lease.complete(&plan)?;
        Ok::<_, anyhow::Error>(lease)
    })
    .await??;
    Ok(Some(lease))
}
