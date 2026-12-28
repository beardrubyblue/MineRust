mod library;
#[cfg(test)]
mod tests;
mod versions;
mod view;
use crate::{
    auth::{self, Account},
    catalog::{self, Plan, Release},
    download::{self, Progress},
    game,
    installations::Lease,
    settings::{self, Settings},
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
enum Target {
    Java,
    Install,
    Play,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Login,
    Restore,
    Inspect,
    Download(Target),
    Removing,
    Game,
}

type Response<T> = std::result::Result<T, String>;
fn report<T>(result: Result<T>) -> Response<T> {
    result.map_err(|e| format!("{e:#}"))
}

#[derive(Clone, Debug)]
enum Message {
    Library(library::Action),
    Reload,
    Catalog(Response<Vec<Release>>),
    ToggleVersions,
    FilterVersions(String),
    MoveVersion(isize),
    ConfirmVersion,
    DismissVersions,
    Select(Release),
    Prepared(u64, Response<Arc<Plan>>),
    Go(Page),
    EditId(String),
    EditJava(String),
    Memory(u32),
    Save(bool),
    Folder,
    Link(&'static str),
    Login,
    SignedIn(u64, Option<Target>, Response<Option<Arc<Account>>>),
    Logout,
    Play,
    Inspect,
    InstallVersion,
    Inspected(u64, Response<download::Estimate>),
    InstallJava,
    Progress,
    Cancel,
    Installed(u64, Response<Option<Arc<Lease>>>),
    Exited(Response<()>),
}

struct App {
    root: PathBuf,
    http: reqwest::Client,
    prefs: Settings,
    draft: Settings,
    account: Option<Arc<Account>>,
    releases: Vec<Release>,
    library: Library,
    picker: Option<Picker>,
    plan: Option<Arc<Plan>>,
    plan_id: u64,
    loading: bool,
    page: Page,
    job: Option<Job>,
    job_id: u64,
    abort: Option<iced::task::Handle>,
    progress: Progress,
    notice: Option<String>,
    error: Option<String>,
    landscape: iced::widget::image::Handle,
}

pub fn run() -> Result<()> {
    let root = settings::data_root()?;
    let http = download::client()?;
    let new = move || {
        let mut app = App::new(root.clone(), http.clone());
        let mut tasks = vec![app.load(), app.scan_library()];
        if !app.prefs.client_id.is_empty() {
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
        let (prefs, error) = match Settings::load(&root) {
            Ok(settings) => (settings, None),
            Err(e) => (Settings::default(), Some(format!("Ошибка настроек — {e}"))),
        };
        Self {
            root,
            http,
            prefs: prefs.clone(),
            draft: prefs,
            account: None,
            releases: vec![],
            library: Library::default(),
            picker: None,
            plan: None,
            plan_id: 0,
            loading: true,
            page: Page::Home,
            job: None,
            job_id: 0,
            abort: None,
            progress: Progress::default(),
            notice: None,
            error,
            landscape: iced::widget::image::Handle::from_bytes(
                include_bytes!("../assets/valley.png").as_slice(),
            ),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.picker.is_some() {
            versions::keys()
        } else if matches!(self.job, Some(Job::Inspect | Job::Download(_))) {
            iced::time::every(Duration::from_millis(150)).map(|_| Message::Progress)
        } else {
            Subscription::none()
        }
    }

    fn load(&mut self) -> Task<Message> {
        self.picker = None;
        self.library.checks.clear();
        self.releases.clear();
        self.loading = true;
        self.plan = None;
        self.plan_id += 1;
        let http = self.http.clone();
        Task::perform(
            async move { report(catalog::releases(&http).await) },
            Message::Catalog,
        )
    }
    fn selected(&self) -> Option<&Release> {
        self.releases.iter().find(|r| r.id == self.prefs.version)
    }
    fn prepare(&mut self) -> Task<Message> {
        let Some(release) = self.selected().cloned() else {
            return Task::none();
        };
        self.plan = None;
        self.loading = true;
        self.plan_id += 1;
        let id = self.plan_id;
        let (http, root, java) = (
            self.http.clone(),
            self.root.clone(),
            self.prefs.java_path.clone(),
        );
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

    fn sign_in(&mut self, interactive: bool, after: Option<Target>) -> Task<Message> {
        if self.prefs.client_id.is_empty() {
            self.draft = self.prefs.clone();
            self.page = Page::Account;
            self.notice = None;
            self.error = None;
            return Task::none();
        }
        let http = self.http.clone();
        let client_id = self.prefs.client_id.clone();
        let id = self.job_id + 1;
        self.job(
            if interactive {
                Job::Login
            } else {
                Job::Restore
            },
            Task::perform(
                async move {
                    report(
                        auth::login(&http, &client_id, interactive)
                            .await
                            .map(|a| a.map(Arc::new)),
                    )
                },
                move |r| Message::SignedIn(id, after, r),
            ),
        )
    }

    fn inspect(&mut self, version: &str) -> Result<Task<Message>> {
        let plan = self.plan.clone().filter(|p| p.version.id == version);
        let release = self.releases.iter().find(|r| r.id == version).cloned();
        if plan.is_none() && release.is_none() {
            anyhow::bail!("Для проверки файлов обновите каталог Mojang");
        }
        let root = self.root.clone();
        let http = self.http.clone();
        let java = self.prefs.java_path.clone();
        self.library.checking = Some(version.to_owned());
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
                            download::inspect(&root, &plan.files, progress).await
                        }
                        .await,
                    )
                },
                move |result| Message::Inspected(id, result),
            ),
        ))
    }

    fn install(&mut self, target: Target) -> Task<Message> {
        let Some(plan) = self.plan.clone() else {
            return Task::none();
        };
        if target != Target::Java {
            match &self.account {
                None => return self.sign_in(true, Some(target)),
                Some(account) if account.needs_refresh() => {
                    return self.sign_in(false, Some(target));
                }
                _ => {}
            }
        }
        self.progress = Progress::default();
        let (http, root, progress) = (self.http.clone(), self.root.clone(), self.progress.clone());
        let id = self.job_id + 1;
        self.job(
            Job::Download(target),
            Task::perform(
                async move {
                    report(
                        async {
                            if target == Target::Java {
                                download::install(
                                    &http,
                                    &root,
                                    &plan.files[..plan.runtime_count],
                                    progress,
                                )
                                .await?;
                                game::check_java(&plan).await?;
                                return Ok(None);
                            }
                            let dir = root.clone();
                            let version = plan.version.id.clone();
                            let lease =
                                tokio::task::spawn_blocking(move || Lease::install(&dir, &version))
                                    .await??;
                            download::install(&http, &root, &plan.files, progress).await?;
                            if target == Target::Install {
                                game::check_java(&plan).await?;
                            }
                            let lease = tokio::task::spawn_blocking(move || {
                                lease.complete(&plan)?;
                                Ok::<_, anyhow::Error>(lease)
                            })
                            .await??;
                            Ok(Some(Arc::new(lease)))
                        }
                        .await,
                    )
                },
                move |result| Message::Installed(id, result),
            ),
        )
    }

    fn start(&mut self, lease: Arc<Lease>) -> Result<Task<Message>> {
        let plan = self.plan.clone().context("Выберите версию")?;
        let account = self.account.clone().context("Войдите в Microsoft")?;
        let prefs = self.prefs.clone();
        self.job = Some(Job::Game);
        Ok(Task::perform(
            async move {
                let _lease = lease;
                report(async {
                    let mut child = game::start(&plan, &prefs, &account).await?;
                    let exit = child.wait().await?;
                    anyhow::ensure!(exit.success(), "Игра завершилась с ошибкой. Проверьте logs/latest.log в каталоге версии");
                    Ok(())
                }.await)
            },
            Message::Exited,
        ))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match self.handle(message) {
            Ok(task) => task,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                Task::none()
            }
        }
    }

    fn handle(&mut self, message: Message) -> Result<Task<Message>> {
        if self.job.is_some()
            && !matches!(
                &message,
                Message::Cancel
                    | Message::Library(library::Action::Scanned(..) | library::Action::Removed(..))
                    | Message::Progress
                    | Message::SignedIn(..)
                    | Message::Inspected(..)
                    | Message::Installed(..)
                    | Message::Exited(..)
                    | Message::Catalog(..)
                    | Message::Prepared(..)
                    | Message::Folder
            )
        {
            return Ok(Task::none());
        }
        match message {
            Message::Library(action) => return self.handle_library(action),
            Message::Reload => {
                self.error = None;
                self.notice = None;
                return Ok(self.load());
            }
            Message::Catalog(result) => {
                self.loading = false;
                self.releases = result.map_err(anyhow::Error::msg)?;
                anyhow::ensure!(!self.releases.is_empty(), "Нет поддерживаемых выпусков");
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
                prefs.save(&self.root)?;
                self.prefs = prefs;
                return Ok(self.prepare());
            }
            Message::Prepared(id, result) if id == self.plan_id => {
                self.loading = false;
                self.plan = Some(result.map_err(anyhow::Error::msg)?);
            }
            Message::Go(page) => {
                self.picker = None;
                self.library.confirm = None;
                self.draft = self.prefs.clone();
                self.page = page;
                self.error = None;
                self.notice = None;
                if page == Page::Library {
                    return Ok(self.scan_library());
                }
            }
            Message::EditId(id) => self.draft.client_id = id,
            Message::EditJava(path) => self.draft.java_path = path,
            Message::Memory(n) => self.draft.memory_gb = n,
            Message::Save(login) => {
                self.draft.validate()?;
                if self.draft.java_path != self.prefs.java_path && !self.draft.java_path.is_empty()
                {
                    anyhow::ensure!(
                        std::path::Path::new(&self.draft.java_path).is_file(),
                        "Файл java.exe не найден"
                    );
                }
                if login {
                    anyhow::ensure!(
                        !self.draft.client_id.is_empty(),
                        "Введите публичный Client ID"
                    )
                }
                let changed = self.prefs.client_id != self.draft.client_id;
                let java = self.prefs.java_path != self.draft.java_path;
                self.draft.save(&self.root)?;
                if changed {
                    self.account = None;
                    auth::logout(&self.prefs.client_id)?;
                }
                self.prefs = self.draft.clone();
                self.page = Page::Home;
                self.error = None;
                self.notice = Some("Настройки сохранены".into());
                let mut tasks = Vec::new();
                if java {
                    self.library.checks.clear();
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
                self.library.confirm = None;
                return Ok(self.sign_in(true, None));
            }
            Message::Logout => {
                auth::logout(&self.prefs.client_id)?;
                self.account = None;
                self.error = None;
                self.notice = Some("Выполнен выход из аккаунта".into());
                self.page = Page::Home;
            }
            Message::SignedIn(id, after, result)
                if id == self.job_id && matches!(self.job, Some(Job::Login | Job::Restore)) =>
            {
                self.abort = None;
                self.job = None;
                self.account = None;
                self.account = result.map_err(anyhow::Error::msg)?;
                if let Some(target) = after {
                    if self.account.is_some() {
                        return Ok(self.install(target));
                    }
                    return Ok(self.sign_in(true, after));
                }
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
                let info = result.map_err(anyhow::Error::msg)?;
                self.library.checks.insert(version.clone(), info);
                info.check_space()?;
                self.notice = Some(if info.missing == 0 {
                    format!(
                        "{version}  ·  Все файлы проверены ({})  ·  Загрузка не нужна",
                        info.cached
                    )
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
            Message::Cancel => {
                if let Some(abort) = self.abort.take() {
                    abort.abort();
                    self.job_id += 1;
                    let previous = self.job.take();
                    self.library.checking = None;
                    self.notice = Some("Операция отменена".into());
                    if matches!(previous, Some(Job::Download(_))) {
                        self.library.checks.clear();
                        return Ok(self.scan_library());
                    }
                }
            }
            Message::Installed(id, result)
                if id == self.job_id && matches!(self.job, Some(Job::Download(_))) =>
            {
                self.abort = None;
                let job = self.job.take();
                // A download can change libraries or the runtime shared by other releases.
                self.library.checks.clear();
                match (job, result) {
                    (_, Err(error)) => self.error = Some(error),
                    (Some(Job::Download(Target::Java)), Ok(_)) => {
                        self.notice = Some("Java проверена и готова к запуску".into());
                    }
                    (Some(Job::Download(Target::Install)), Ok(Some(_))) => {
                        self.notice = Some(format!("Minecraft {} установлен", self.prefs.version));
                    }
                    (Some(Job::Download(Target::Play)), Ok(Some(lease))) => {
                        return Ok(Task::batch([self.start(lease)?, self.scan_library()]));
                    }
                    _ => self.error = Some("Установка не завершена".into()),
                }
                return Ok(self.scan_library());
            }
            Message::Exited(result) => {
                self.job = None;
                result.map_err(anyhow::Error::msg)?;
                self.notice = Some("Игра закрыта".into());
            }
            _ => {}
        }
        Ok(Task::none())
    }
}
