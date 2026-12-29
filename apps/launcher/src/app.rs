mod diagnostics;
mod launch;
mod library;
mod login;
mod readiness;
mod runtimes;
#[cfg(test)]
mod tests;
mod updater;
mod versions;
mod view;
use crate::{
    auth::{self, Account},
    catalog::{self, Plan, Release},
    download::{self, Progress},
    game,
    installations::Lease,
    journal::Journal,
    memory::Memory,
    settings::{self, Settings},
    storage::Usage,
};
use anyhow::{Context, Result};
use iced::{Size, Subscription, Task, Theme, window};
use library::Library;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use versions::Picker;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Home,
    Library,
    Settings,
    Account,
    Registration,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Section {
    Memory,
    Java,
    Window,
}

#[derive(Clone, Copy, Debug)]
enum OptionKey {
    AutoMemory,
    Minimize,
    Restore,
    Tray,
    Remember,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Java,
    Install,
    Play,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Restarting,
    Login,
    Restore,
    Inspect,
    Probe,
    Download(Target),
    Removing,
    Starting,
    Game,
}

type Response<T> = std::result::Result<T, String>;
fn report<T>(result: Result<T>) -> Response<T> {
    result.map_err(|e| format!("{e:#}"))
}

#[derive(Clone, Debug)]
enum Message {
    Update(updater::Action),
    Library(library::Action),
    Reload,
    Catalog(u64, Response<Vec<Release>>),
    ToggleVersions,
    FilterVersions(String),
    MoveVersion(isize),
    ConfirmVersion,
    DismissVersions,
    Select(Release),
    Prepared(u64, Response<Arc<Plan>>),
    Go(Page),
    Section(Section),
    Toggle(OptionKey, bool),
    RefreshMemory,
    EditId(String),
    EditJava(String),
    EditMajor(u32),
    ToggleJavaPath,
    ToggleJavaDownloads,
    AutoJava,
    Memory(u32),
    Save(bool),
    Folder,
    ToggleJournal,
    Measured(Option<Usage>),
    CopyJournal,
    OpenJournal,
    CloseRequested(window::Id),
    WindowReady(window::Id),
    #[cfg(windows)]
    TrayFailed(window::Id),
    Link(&'static str),
    Login,
    LoginStep(u64, auth::Step),
    SignedIn(u64, Response<Option<Arc<Account>>>),
    Logout,
    Play,
    Inspect,
    InstallVersion,
    Inspected(u64, Response<readiness::Report>),
    InstallJava,
    ProbeJava,
    Probed(u64, Result<PathBuf, game::Failure>),
    RescanJava,
    ScanDisks,
    StopScan,
    JavaScanned(u64, bool),
    SelectJava(PathBuf),
    ManageJava(u32),
    ManagedJava(u64, Result<PathBuf, Arc<anyhow::Error>>),
    Progress,
    Pause(u64, bool),
    RetryDownload(u64),
    Cancel,
    Installed(u64, Result<Option<Arc<Lease>>, Arc<anyhow::Error>>),
    Spawned(u64),
    Exited(u64, Result<(), game::Failure>),
}

struct App {
    root: PathBuf,
    http: reqwest::Client,
    prefs: Settings,
    settings_warning: Option<&'static str>,
    draft: Settings,
    section: Section,
    memory: Memory,
    account: Option<Arc<Account>>,
    login: login::Login,
    releases: Vec<Release>,
    catalog_warning: Option<String>,
    fallback: Option<Arc<Plan>>,
    library: Library,
    updater: updater::Updater,
    journal: Journal,
    journal_open: bool,
    journal_note: Option<&'static str>,
    usage: Option<Usage>,
    measuring: bool,
    minimized: Option<window::Id>,
    window: Option<window::Id>,
    picker: Option<Picker>,
    plan: Option<Arc<Plan>>,
    verified_java: Option<PathBuf>,
    runtimes: runtimes::Manager,
    plan_id: u64,
    loading: bool,
    page: Page,
    job: Option<Job>,
    job_id: u64,
    abort: Option<iced::task::Handle>,
    progress: Progress,
    notice: Option<String>,
    error: Option<String>,
    launch_error: Option<game::Failure>,
    landscape: iced::widget::image::Handle,
}

pub fn run() -> Result<()> {
    let root = settings::data_root()?;
    let http = download::client()?;
    let new = move || {
        let mut app = App::new(root.clone(), http.clone());
        app.journal.enable(&root);
        if let Some(message) = app.settings_warning {
            app.journal.error(message);
        }
        let mut tasks = vec![app.load(), app.scan_library()];
        #[cfg(windows)]
        tasks.push(crate::instance::mark_window(
            root.clone(),
            app.prefs.remember_window,
        ));
        tasks.push(window::oldest().and_then(|id| Task::done(Message::WindowReady(id))));
        if crate::updates::SUPPORTED {
            tasks.push(app.update_launcher(updater::Action::Check));
        }
        if app.settings_warning.is_none() && !app.prefs.client_id.is_empty() {
            tasks.push(app.sign_in(false, None));
        }
        (app, Task::batch(tasks))
    };
    iced::application(new, App::update, App::view)
        .title("MineRust")
        .window(window::Settings {
            size: Size::new(1040., 654.),
            min_size: Some(Size::new(840., 540.)),
            position: window::Position::Centered,
            exit_on_close_request: false,
            icon: view::window_icon(),
            ..Default::default()
        })
        .theme(|_: &App| Theme::Dark)
        .style(|_, _| iced::theme::Style {
            background_color: view::BG,
            text_color: view::FG,
        })
        .default_font(view::FONT)
        .subscription(App::subscription)
        .run()
        .map_err(|e| anyhow::anyhow!("{e}"))
}

impl App {
    fn new(root: PathBuf, http: reqwest::Client) -> Self {
        let (prefs, settings_warning) = Settings::recover(&root);
        let releases = catalog::saved_releases(&root).unwrap_or_default();
        Self {
            root,
            http,
            prefs: prefs.clone(),
            draft: prefs,
            section: Section::Memory,
            memory: Memory::read(),
            account: None,
            login: login::Login::default(),
            releases,
            catalog_warning: None,
            fallback: None,
            library: Library::default(),
            updater: updater::Updater::new(),
            journal: Journal::default(),
            journal_open: false,
            journal_note: None,
            usage: None,
            measuring: false,
            minimized: None,
            window: None,
            picker: None,
            plan: None,
            verified_java: None,
            runtimes: runtimes::Manager::default(),
            plan_id: 0,
            loading: true,
            page: Page::Home,
            job: None,
            job_id: 0,
            abort: None,
            progress: Progress::default(),
            notice: None,
            error: None,
            settings_warning,
            launch_error: None,
            landscape: iced::widget::image::Handle::from_bytes(
                include_bytes!("../assets/valley.png").as_slice(),
            ),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![window::close_requests().map(Message::CloseRequested)];
        subscriptions.push(iced::event::listen_with(|event, _, id| {
            matches!(event, iced::Event::Window(window::Event::Focused))
                .then_some(Message::WindowReady(id))
        }));
        if self.job.is_none()
            && (self.page == Page::Settings || (self.page == Page::Home && self.prefs.auto_memory))
        {
            subscriptions
                .push(iced::time::every(Duration::from_secs(5)).map(|_| Message::RefreshMemory));
        }
        if self.journal_open {
            subscriptions.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    repeat: false,
                    ..
                }) => Some(Message::ToggleJournal),
                _ => None,
            }));
        } else if self.picker.is_some() {
            subscriptions.push(versions::keys());
        }
        if matches!(self.job, Some(Job::Inspect | Job::Download(_)))
            || self.updater.downloading()
            || self.runtimes.search.is_some()
        {
            subscriptions
                .push(iced::time::every(Duration::from_millis(150)).map(|_| Message::Progress));
        }
        Subscription::batch(subscriptions)
    }

    fn load(&mut self) -> Task<Message> {
        self.picker = None;
        self.catalog_warning = None;
        if self.plan.is_some() {
            self.fallback = self.plan.take();
        }
        self.loading = true;
        self.plan_id += 1;
        let id = self.plan_id;
        let http = self.http.clone();
        Task::perform(
            async move { report(catalog::releases(&http).await) },
            move |result| Message::Catalog(id, result),
        )
    }
    fn catalog_failed(&mut self, reason: &str) {
        self.loading = false;
        self.plan = self.fallback.take();
        let note = if self.plan.is_some() {
            "Используем данные этого сеанса."
        } else if self.releases.iter().any(|r| !r.supported()) {
            "Список версий открыт из кэша. Для запуска обновите каталог."
        } else {
            "Проверьте сеть и повторите загрузку."
        };
        self.journal.error("Не удалось обновить данные Mojang");
        self.catalog_warning = Some(format!("{reason}. {note}"));
    }
    fn selected(&self) -> Option<&Release> {
        self.releases.iter().find(|r| r.id == self.prefs.version)
    }
    fn prepare(&mut self) -> Task<Message> {
        let Some(release) = self.selected().filter(|r| r.supported()).cloned() else {
            return Task::none();
        };
        self.catalog_warning = None;
        self.plan = None;
        self.loading = true;
        self.plan_id += 1;
        let id = self.plan_id;
        let (http, root, java) = (self.http.clone(), self.root.clone(), self.prefs.clone());
        Task::perform(
            async move {
                report(
                    catalog::prepare(&http, &root, &release, &java)
                        .await
                        .map(Arc::new),
                )
            },
            move |result| Message::Prepared(id, result),
        )
    }

    fn job(&mut self, job: Job, task: Task<Message>) -> Task<Message> {
        self.picker = None;
        let (task, handle) = task.abortable();
        self.abort = Some(handle);
        self.job = Some(job);
        self.job_id += 1;
        self.error = None;
        self.notice = None;
        task
    }

    fn inspect(&mut self, version: &str) -> Result<Task<Message>> {
        let plan = self.plan.clone().filter(|p| p.version.id == version);
        let release = self
            .releases
            .iter()
            .find(|r| r.id == version && r.supported())
            .cloned();
        if plan.is_none() && release.is_none() {
            anyhow::bail!("Для проверки файлов обновите каталог Mojang");
        }
        let root = self.root.clone();
        let http = self.http.clone();
        let java = self.prefs.clone();
        self.library.checking = Some(version.to_owned());
        self.journal.info("Начата проверка файлов");
        self.progress = Progress::default();
        let progress = self.progress.clone();
        let id = self.job_id + 1;
        Ok(self.job(
            Job::Inspect,
            Task::perform(
                async move {
                    report(
                        async {
                            let plan = match plan {
                                Some(plan) => plan,
                                None => {
                                    let release =
                                        release.context("Выпуск отсутствует в каталоге Mojang")?;
                                    Arc::new(catalog::prepare(&http, &root, &release, &java).await?)
                                }
                            };
                            readiness::check(&http, &root, &plan, progress).await
                        }
                        .await,
                    )
                },
                move |result| Message::Inspected(id, result),
            ),
        ))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = match self.handle(message) {
            Ok(task) => task,
            Err(e) => {
                self.launch_error = None;
                self.error = Some(format!("{e:#}"));
                Task::none()
            }
        };
        if self.error.is_none() {
            self.launch_error = None;
            self.login.failed = false;
        }
        task
    }

    fn can_browse(&self) -> bool {
        self.job.is_none()
            || (matches!(self.job, Some(Job::Download(_)))
                && (self.page != Page::Settings || self.draft == self.prefs))
    }

    fn handle(&mut self, message: Message) -> Result<Task<Message>> {
        if let Message::Update(action) = message {
            return Ok(self.update_launcher(action));
        }
        if self.job == Some(Job::Restarting) {
            return Ok(Task::none());
        }
        if let Message::WindowReady(id) = message {
            self.window = Some(id);
            self.minimized = None;
            return Ok(Task::none());
        }
        #[cfg(windows)]
        if let Message::TrayFailed(id) = message {
            self.journal
                .error("Значок в трее недоступен. Окно свёрнуто на панель задач.");
            return Ok(window::minimize(id, true));
        }
        if self.job.is_some()
            && !(self.can_browse()
                && matches!(
                    message,
                    Message::Go(Page::Home | Page::Library | Page::Settings) | Message::Section(_)
                ))
            && !matches!(
                &message,
                Message::Cancel
                    | Message::Pause(..)
                    | Message::RetryDownload(_)
                    | Message::CloseRequested(_)
                    | Message::ToggleJournal
                    | Message::Measured(_)
                    | Message::CopyJournal
                    | Message::OpenJournal
                    | Message::Spawned(_)
                    | Message::Library(library::Action::Scanned(..) | library::Action::Removed(..))
                    | Message::Progress
                    | Message::LoginStep(..)
                    | Message::SignedIn(..)
                    | Message::Inspected(..)
                    | Message::Installed(..)
                    | Message::ManagedJava(..)
                    | Message::Probed(..)
                    | Message::JavaScanned(..)
                    | Message::StopScan
                    | Message::Exited(..)
                    | Message::Catalog(..)
                    | Message::Prepared(..)
                    | Message::Folder
            )
        {
            return Ok(Task::none());
        }
        match message {
            Message::Progress => self.runtimes.collect(self.required_java()),
            Message::JavaScanned(id, ok) => self.runtimes.finish(id, ok, self.required_java()),
            Message::Section(section) => return Ok(self.select_section(section)),
            Message::ScanDisks => return Ok(self.scan_java(true)),
            Message::StopScan => {
                self.runtimes.collect(self.required_java());
                self.runtimes.stop();
            }
            Message::SelectJava(exe) => self.select_java(exe)?,
            Message::ToggleJavaPath => {
                self.runtimes.edit_path = !self.runtimes.edit_path;
                if self.runtimes.edit_path {
                    use iced::widget::operation;
                    return Ok(Task::batch([
                        operation::snap_to("settings-form", operation::RelativeOffset::START),
                        operation::focus("java-path"),
                    ]));
                }
            }
            Message::ToggleJavaDownloads => {
                self.runtimes.show_downloads = !self.runtimes.show_downloads;
                if self.runtimes.show_downloads {
                    use iced::widget::operation;
                    return Ok(operation::snap_to(
                        "settings-form",
                        operation::RelativeOffset::END,
                    ));
                }
            }
            Message::EditMajor(major) => {
                if self.editing_java() == Some(major) {
                    return Ok(Task::none());
                }
                self.runtimes.major = Some(major);
                self.runtimes.edit_path = false;
                self.notice = None;
                self.error = None;
            }
            Message::AutoJava => {
                if let Some(major) = self.editing_java() {
                    self.draft.set_java(major, String::new());
                } else {
                    self.draft.java_path.clear();
                }
                self.runtimes.edit_path = false;
                self.error = None;
                self.notice = None;
            }
            Message::EditJava(path) => {
                if let Some(major) = self.editing_java() {
                    self.draft.set_java(major, path);
                }
            }
            Message::CloseRequested(id) => {
                #[cfg(windows)]
                if !crate::desktop::quitting() && self.prefs.close_to_tray {
                    self.minimized = Some(id);
                    return Ok(crate::desktop::to_tray(id).then(move |hidden| {
                        if hidden {
                            Task::none()
                        } else {
                            Task::done(Message::TrayFailed(id))
                        }
                    }));
                }
                if matches!(self.job, Some(Job::Starting | Job::Game)) {
                    self.minimized = Some(id);
                    return Ok(window::minimize(id, true));
                }
                // Invalidate queued login or download completions before the
                // window manager receives the close command.
                self.updater.cancel();
                self.runtimes.stop();
                self.login.after = None;
                if let Some(handle) = self.abort.take() {
                    handle.abort();
                    self.job_id += 1;
                    self.job = None;
                }
                return Ok(window::close(id));
            }
            Message::ToggleJournal => {
                self.picker = None;
                self.library.confirm = None;
                self.journal_open = !self.journal_open;
                self.journal_note = None;
                if self.journal_open && !self.measuring {
                    self.memory = Memory::read();
                    self.measuring = true;
                    self.usage = None;
                    let root = self.root.clone();
                    return Ok(Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || Usage::read(&root))
                                .await
                                .ok()
                        },
                        Message::Measured,
                    ));
                }
            }
            Message::Measured(usage) => {
                self.measuring = false;
                self.usage = usage;
            }
            Message::CopyJournal if self.journal_open => {
                self.journal_note = Some("Диагностика и события сеанса скопированы");
                return Ok(iced::clipboard::write(self.diagnostic_report()));
            }
            Message::OpenJournal if self.journal_open => {
                let result = self
                    .journal
                    .file()
                    .and_then(|path| Ok(open::that_detached(path)?));
                self.journal_note = result
                    .err()
                    .map(|_| "Не удалось открыть журнал. Скопируйте события из окна.");
            }
            Message::Library(action) => return self.handle_library(action),
            Message::Reload => {
                self.error = None;
                self.notice = None;
                return Ok(self.load());
            }
            Message::Catalog(id, result) if id == self.plan_id => {
                let releases = match result {
                    Ok(list) if !list.is_empty() => list,
                    Ok(_) => {
                        self.catalog_failed("Пустой каталог Mojang");
                        return Ok(Task::none());
                    }
                    Err(reason) => {
                        self.catalog_failed(&reason);
                        return Ok(Task::none());
                    }
                };
                if self.selected().is_none_or(|old| !releases.contains(old)) {
                    self.fallback = None;
                }
                if self.releases != releases {
                    self.library.checks.clear();
                    if catalog::remember(&self.root, &releases).is_err() {
                        self.journal.error(
                            "Не удалось сохранить копию каталога. Список доступен в этом сеансе.",
                        );
                    }
                }
                self.releases = releases;
                if self.selected().is_none() {
                    self.prefs.version = self.releases[0].id.clone();
                    self.draft.version = self.prefs.version.clone();
                }
                return Ok(self.prepare());
            }
            Message::ToggleVersions => {
                if self.picker.is_some() {
                    self.picker = None;
                } else if matches!(self.page, Page::Home | Page::Library)
                    && self.library.confirm.is_none()
                    && !self.releases.is_empty()
                {
                    self.picker = Some(Picker::default());
                    return Ok(iced::widget::operation::focus(versions::SEARCH));
                }
            }
            Message::DismissVersions => self.picker = None,
            Message::FilterVersions(query) => {
                if let Some(picker) = &mut self.picker {
                    return Ok(picker.filter(query));
                }
            }
            Message::MoveVersion(step) => {
                if let Some(picker) = &mut self.picker {
                    return Ok(picker.move_by(step, &self.releases));
                }
            }
            Message::ConfirmVersion => {
                if let Some(picker) = &self.picker
                    && let Some(release) = picker
                        .matches(&self.releases, &self.prefs.version)
                        .get(picker.cursor)
                {
                    return self.handle(Message::Select((*release).clone()));
                }
            }
            Message::Select(r) => {
                self.picker = None;
                if !self.releases.contains(&r)
                    || (self.plan.is_some() && self.prefs.version == r.id)
                {
                    return Ok(Task::none());
                }
                self.error = None;
                self.notice = None;
                let mut prefs = self.prefs.clone();
                prefs.version = r.id;
                if self.settings_warning.is_none() {
                    prefs.save(&self.root)?;
                }
                self.prefs = prefs;
                self.fallback = None;
                return Ok(self.prepare());
            }
            Message::Prepared(id, result) if id == self.plan_id => {
                self.loading = false;
                match result {
                    Ok(plan) => {
                        self.fallback = None;
                        // Keep a missing legacy executable editable for its
                        // original release without applying it to every JDK.
                        let major = plan.version.java_version.major_version;
                        self.prefs.bind_legacy_java(major);
                        self.draft.bind_legacy_java(major);
                        self.plan = Some(plan);
                    }
                    Err(reason) => self.catalog_failed(&reason),
                }
            }
            Message::Go(page) => {
                self.journal_open = false;
                self.picker = None;
                self.library.confirm = None;
                self.draft = self.prefs.clone();
                self.page = page;
                if page == Page::Settings {
                    self.runtimes.major = None;
                    self.memory = Memory::read();
                    self.section = Section::Memory;
                    self.runtimes.edit_path = false;
                }
                self.error = None;
                self.notice = None;
                if page == Page::Library {
                    return Ok(self.scan_library());
                }
            }
            Message::EditId(id) => self.draft.client_id = id,
            Message::RefreshMemory => self.memory = Memory::read(),
            Message::Memory(n) => {
                self.draft.auto_memory = false;
                self.draft.memory_gb = n;
            }
            Message::Toggle(key, enabled) => match key {
                OptionKey::AutoMemory => self.draft.auto_memory = enabled,
                OptionKey::Minimize => self.draft.minimize_on_launch = enabled,
                OptionKey::Restore => self.draft.restore_on_exit = enabled,
                OptionKey::Tray => self.draft.close_to_tray = enabled,
                OptionKey::Remember => self.draft.remember_window = enabled,
            },
            Message::Save(login) => {
                self.draft.validate()?;
                self.draft.check_new_paths(&self.prefs)?;
                if login {
                    anyhow::ensure!(
                        !self.draft.client_id.is_empty(),
                        "Введите публичный Client ID"
                    )
                }
                let changed = self.prefs.client_id != self.draft.client_id;
                let java = !self.same_java();
                let refresh_plan = java
                    && self.required_java().is_none_or(|major| {
                        self.prefs.java_for(major) != self.draft.java_for(major)
                    });
                self.draft.save(&self.root)?;
                self.settings_warning = None;
                if changed {
                    self.account = None;
                    auth::logout(&self.prefs.client_id)?;
                }
                self.prefs = self.draft.clone();
                #[cfg(windows)]
                crate::desktop::remember(self.prefs.remember_window);
                self.journal.success("Настройки сохранены");
                self.page = Page::Home;
                self.error = None;
                self.notice = Some("Настройки сохранены".into());
                let mut tasks = Vec::new();
                if java {
                    self.library.checks.clear();
                }
                if refresh_plan {
                    self.fallback = None;
                    tasks.push(self.prepare());
                }
                if login {
                    tasks.push(self.sign_in(true, None));
                }
                return Ok(Task::batch(tasks));
            }
            Message::Folder => {
                self.picker = None;
                std::fs::create_dir_all(&self.root)?;
                open::that_detached(&self.root)?;
            }
            Message::Link(url) => open::that_detached(url)?,
            Message::Login => {
                self.picker = None;
                self.journal_open = false;
                self.library.confirm = None;
                return Ok(self.sign_in(true, None));
            }
            Message::Logout => {
                auth::logout(&self.prefs.client_id)?;
                self.account = None;
                self.journal.success("Выполнен выход из аккаунта");
                self.error = None;
                self.notice = Some("Выполнен выход из аккаунта".into());
                self.page = Page::Home;
            }
            Message::LoginStep(id, step)
                if id == self.job_id && matches!(self.job, Some(Job::Login | Job::Restore)) =>
            {
                self.login.step = step;
                self.journal.info(step.status().1);
            }
            Message::SignedIn(id, result)
                if id == self.job_id && matches!(self.job, Some(Job::Login | Job::Restore)) =>
            {
                return self.finish_login(result);
            }
            Message::Play => return Ok(self.install(Target::Play)),
            Message::InstallVersion => return Ok(self.install(Target::Install)),
            Message::Inspect => return self.inspect(&self.prefs.version.clone()),
            Message::Inspected(id, result)
                if id == self.job_id && self.job == Some(Job::Inspect) =>
            {
                self.abort = None;
                self.job = None;
                let version = self
                    .library
                    .checking
                    .take()
                    .unwrap_or_else(|| self.prefs.version.clone());
                if result.is_err() {
                    self.journal.error("Не удалось проверить файлы");
                }
                let report = result.map_err(anyhow::Error::msg)?;
                let info = report.files;
                if self.prefs.version == version {
                    self.log_readiness(&report);
                }
                self.library.checks.insert(version.clone(), info);
                info.check_space()
                    .inspect_err(|problem| self.journal.download_problem(*problem))?;
                if info.missing > 0 {
                    self.journal
                        .info("Часть файлов нужно загрузить или восстановить");
                } else {
                    self.journal
                        .success("Проверка завершена. Все файлы в порядке");
                }
                self.notice = Some(if info.missing == 0 {
                    format!(
                        "{version}  ·  Все файлы проверены ({})  ·  Загрузка не нужна",
                        info.cached
                    )
                } else if info.bytes == 0 {
                    format!("{version}  ·  Файлы уже загружены. Завершите установку с диска")
                } else {
                    format!(
                        "{version}  ·  В кэше {}/{}  ·  Скачать {}  ·  Свободно {}",
                        info.cached,
                        info.cached + info.missing,
                        download::format_size(info.bytes),
                        download::format_size(info.available)
                    )
                });
            }
            Message::InstallJava => return Ok(self.install(Target::Java)),
            Message::ProbeJava => return self.probe_draft(),
            Message::Probed(id, result) if self.job == Some(Job::Probe) && self.job_id == id => {
                self.abort = None;
                self.job = None;
                match result {
                    Ok(exe) => {
                        self.verified_java = Some(exe);
                        self.journal.success("Проверена выбранная Java");
                        self.notice = Some("Java проверена и готова к запуску".to_owned());
                    }
                    Err(reason) => {
                        self.verified_java = None;
                        self.launch_failed(reason);
                    }
                }
            }
            Message::ManageJava(major) => return self.manage_java(major),
            Message::ManagedJava(id, result)
                if self.job_id == id && self.runtimes.installing.is_some() =>
            {
                return Ok(self.finish_java(result));
            }
            Message::RescanJava => {
                let scan = self.scan_java(false);
                if self.loading
                    || self
                        .required_java()
                        .is_some_and(|m| !self.prefs.java_for(m).is_empty())
                    || !self.selected().is_some_and(|r| r.supported())
                {
                    return Ok(scan);
                }
                self.verified_java = None;
                self.library.checks.clear();
                self.error = None;
                self.notice = None;
                self.fallback = self.plan.take();
                return Ok(Task::batch([scan, self.prepare()]));
            }
            Message::RetryDownload(id)
                if id == self.job_id && matches!(self.job, Some(Job::Download(_))) =>
            {
                self.progress.retry_now();
            }
            Message::Pause(id, paused)
                if id == self.job_id && matches!(self.job, Some(Job::Download(_))) =>
            {
                if self.progress.pause(paused) {
                    self.journal.info(if paused {
                        "Загрузка приостановлена"
                    } else {
                        "Загрузка продолжена"
                    });
                }
            }
            Message::Cancel => {
                if let Some(abort) = self.abort.take() {
                    abort.abort();
                    self.job_id += 1;
                    let previous = self.job.take();
                    self.runtimes.installing = None;
                    self.login.after = None;
                    self.journal.info("Операция отменена");
                    self.library.checking = None;
                    self.notice = Some(
                        if matches!(
                            previous,
                            Some(Job::Download(Target::Play | Target::Install))
                        ) {
                            "Установка прервана. Уже загруженные файлы сохранены."
                        } else {
                            "Операция отменена"
                        }
                        .into(),
                    );
                    if matches!(previous, Some(Job::Download(_))) {
                        self.library.checks.clear();
                        return Ok(self.scan_library());
                    }
                }
            }
            Message::Installed(id, result)
                if id == self.job_id && matches!(self.job, Some(Job::Download(_))) =>
            {
                return self.finish_install(result);
            }
            Message::Spawned(id) if id == self.job_id && self.job == Some(Job::Starting) => {
                self.job = Some(Job::Game);
                self.journal.success("Процесс игры запущен");
                if self.prefs.minimize_on_launch
                    && self.minimized.is_none()
                    && let Some(id) = self.window
                {
                    self.minimized = Some(id);
                    return Ok(window::minimize(id, true));
                }
            }
            Message::Exited(id, result)
                if id == self.job_id && matches!(self.job, Some(Job::Starting | Job::Game)) =>
            {
                self.job = None;
                #[cfg(windows)]
                crate::desktop::playing(false);
                let restore = self.prefs.restore_on_exit || result.is_err();
                match result {
                    Ok(()) => {
                        self.journal.success("Игра закрыта штатно");
                        self.notice = Some("Игра закрыта".into());
                    }
                    Err(reason) => self.launch_failed(reason),
                }
                if let Some(window) = self.minimized.take().or(self.window)
                    && restore
                {
                    #[cfg(windows)]
                    return Ok(crate::desktop::restore(window));
                    #[cfg(not(windows))]
                    return Ok(window::minimize(window, false));
                }
            }
            _ => {}
        }
        Ok(Task::none())
    }
}
