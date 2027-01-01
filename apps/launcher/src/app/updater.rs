//! Checking and staging are independent of authentication, installation and play.
//! The sole exclusive operation is an explicit, non-cancellable restart.
use super::{App, Job, Message, Page, Task};
use crate::download::Progress;
use crate::updates::{self, Check, Launcher, Update};

#[derive(Clone, Debug)]
pub(super) enum Action {
    Check,
    Checked(u64, Option<Check>),
    Download,
    Pause(u64, bool),
    Downloaded(u64, bool),
    Cancel,
    Restart,
    Restarted(u64, bool),
}

pub(super) enum State {
    Idle,
    Checking,
    Unreachable,
    Current,
    NoRelease,
    Available(Update),
    Downloading(Update, Progress),
    Failed(Update),
    Ready(Update),
    Restarting,
    RestartFailed,
}

pub(super) struct Updater {
    pub state: State,
    launcher: Option<Launcher>,
    pub generation: u64,
    abort: Option<iced::task::Handle>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            generation: 0,
            abort: None,
            launcher: Launcher::current().ok(),
        }
    }

    pub fn downloading(&self) -> bool {
        matches!(self.state, State::Downloading(..))
    }

    pub fn cancel(&mut self) {
        if let Some(abort) = self.abort.take() {
            abort.abort();
            self.generation += 1;
            if let State::Downloading(release, _) = &self.state {
                self.state = State::Available(release.clone());
            }
        }
    }
}

impl App {
    // A transfer already in progress keeps the GUI alive. Don't start a new
    // transfer between preparing a low-memory launch and closing the window.
    pub(super) fn can_download_update(&self) -> bool {
        !(self.job == Some(Job::Starting)
            && self.prefs.minimize_on_launch
            && self.prefs.release_memory)
    }

    pub(super) fn can_restart(&self) -> bool {
        self.job.is_none()
            && !self.journal_open
            && self.picker.is_none()
            && (self.page == Page::Home
                || (self.page == Page::Settings && self.draft == self.prefs))
    }

    pub(super) fn update_launcher(&mut self, action: Action) -> Task<Message> {
        if self.job == Some(Job::Restarting) && !matches!(action, Action::Restarted(..)) {
            return Task::none();
        }
        let can_restart = self.can_restart();
        let can_download = self.can_download_update();
        let updater = &mut self.updater;
        let root = self.root.clone();
        let id = updater.generation;
        match action {
            Action::Check
                if matches!(
                    updater.state,
                    State::Idle
                        | State::Current
                        | State::Unreachable
                        | State::NoRelease
                        | State::RestartFailed
                ) =>
            {
                updater.generation += 1;
                updater.state = State::Checking;
                return Task::perform(
                    async move { updates::check(root).await.ok() },
                    move |result| Message::Update(Action::Checked(id + 1, result)),
                );
            }
            Action::Checked(n, result) if n == id && matches!(updater.state, State::Checking) => {
                updater.state = match result {
                    None => State::Unreachable,
                    Some(Check::NoRelease) => State::NoRelease,
                    Some(Check::Current) => State::Current,
                    Some(Check::Available(release)) => State::Available(release),
                    Some(Check::Ready(release)) => State::Ready(release),
                };
            }
            Action::Download if can_download => {
                let (State::Available(release) | State::Failed(release)) = &updater.state else {
                    return Task::none();
                };
                let release = release.clone();
                let progress = Progress::single_file(release.size);
                updater.generation += 1;
                updater.state = State::Downloading(release.clone(), progress.clone());
                self.journal.info("Загружаем обновление MineRust");
                let (task, abort) = Task::perform(
                    async move { release.download(root, &progress).await.is_ok() },
                    move |ok| Message::Update(Action::Downloaded(id + 1, ok)),
                )
                .abortable();
                updater.abort = Some(abort);
                return task;
            }
            Action::Pause(n, pause) if n == id => {
                if let State::Downloading(_, progress) = &updater.state {
                    progress.pause(pause);
                }
            }
            Action::Cancel if updater.downloading() => {
                updater.cancel();
                self.journal.info("Загрузка обновления отменена");
            }
            Action::Downloaded(n, ok) if n == id => {
                if let State::Downloading(release, _) = &updater.state {
                    updater.abort = None;
                    updater.state = if ok {
                        self.journal
                            .success("Обновление MineRust загружено и проверено");
                        State::Ready(release.clone())
                    } else {
                        self.journal
                            .error("Не удалось загрузить или проверить обновление MineRust");
                        State::Failed(release.clone())
                    };
                }
            }
            Action::Restart if can_restart => {
                let State::Ready(release) = &updater.state else {
                    return Task::none();
                };
                let release = release.clone();
                let launcher = updater.launcher.clone();
                updater.generation += 1;
                updater.state = State::Restarting;
                self.job = Some(Job::Restarting);
                self.journal
                    .info("Перезапускаем MineRust для установки обновления");
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            launcher.is_some_and(|exe| exe.restart(&root, &release).is_ok())
                        })
                        .await
                        .unwrap_or(false)
                    },
                    move |ok| Message::Update(Action::Restarted(id + 1, ok)),
                );
            }
            Action::Restarted(n, ok) if n == id && self.job == Some(Job::Restarting) => {
                if ok {
                    return iced::exit();
                }
                self.job = None;
                updater.state = State::RestartFailed;
                self.journal.error("Обновление не установлено. Проверьте права на папку лаунчера и повторите проверку.");
            }
            _ => {}
        }
        Task::none()
    }
}
