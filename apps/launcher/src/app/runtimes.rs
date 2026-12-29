use super::{App, Job, Message, Page, Section, Target};
use crate::{
    catalog, download, game,
    java::{self, Origin, Runtime, Search},
};
use anyhow::{Context, Result, ensure};
use iced::Task;
use std::{path::PathBuf, sync::Arc};

#[derive(Default)]
pub(super) struct Manager {
    pub major: Option<u32>,
    pub edit_path: bool,
    pub show_downloads: bool,
    pub rows: Vec<Runtime>,
    pub search: Option<Arc<Search>>,
    pub full: bool,
    pub status: Option<String>,
    started: Option<std::time::Instant>,
    pub installing: Option<u32>,
    generation: u64,
}

impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(worker) = &self.search {
            worker.cancel();
        }
    }
}

impl Manager {
    pub fn collect(&mut self, required: Option<u32>) {
        let Some(search) = &self.search else { return };
        let found = search.drain();
        if found.is_empty() {
            return;
        }
        for item in found {
            if !self.rows.iter().any(|r| r.exe == item.exe) {
                self.rows.push(item);
            }
        }
        self.rows.sort_by_key(|r| {
            (
                !r.compatible(required),
                r.origin == Origin::External,
                std::cmp::Reverse(r.major),
            )
        });
    }

    pub fn stop(&mut self) {
        if let Some(worker) = self.search.take() {
            worker.cancel();
            self.status = Some("Поиск остановлен".into());
            self.started = None;
        }
    }

    pub fn finish(&mut self, id: u64, ok: bool, required: Option<u32>) {
        if id != self.generation || self.search.is_none() {
            return;
        }
        self.collect(required);
        self.search = None;
        let elapsed = self
            .started
            .take()
            .map_or(0., |start| start.elapsed().as_secs_f32());
        self.status = Some(if !ok {
            "Ошибка поиска".into()
        } else if self.full {
            let seconds = format!("{elapsed:.2}").replace('.', ",");
            format!("Поиск завершён за {seconds} с")
        } else {
            "Быстрый поиск завершён".into()
        });
    }
}

impl App {
    pub(super) fn editing_java(&self) -> Option<u32> {
        self.runtimes.major.or_else(|| self.required_java())
    }

    pub(super) fn java_path(&self) -> &str {
        self.editing_java()
            .map_or(&self.draft.java_path, |major| self.draft.java_for(major))
    }

    pub(super) fn required_java(&self) -> Option<u32> {
        self.plan
            .as_ref()
            .map(|plan| plan.version.java_version.major_version)
    }

    pub(super) fn scan_java(&mut self, full: bool) -> Task<Message> {
        let manager = &mut self.runtimes;
        manager.stop();
        let worker = Arc::new(Search::default());
        manager.generation += 1;
        manager.search = Some(worker.clone());
        manager.full = full;
        manager.status = None;
        manager.started = Some(std::time::Instant::now());
        let id = manager.generation;
        let root = self.root.clone();
        let mut selected: Vec<PathBuf> = manager
            .rows
            .iter()
            .filter(|r| r.origin == Origin::External && !full)
            .map(|r| r.exe.clone())
            .collect();
        selected.extend(self.draft.java_paths.values().map(PathBuf::from));
        if !self.prefs.java_path.is_empty() {
            selected.push(self.prefs.java_path.clone().into());
        }
        manager.rows.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || worker.run(&root, full, selected))
                    .await
                    .is_ok()
            },
            move |ok| Message::JavaScanned(id, ok),
        )
    }

    pub(super) fn select_section(&mut self, section: Section) -> Task<Message> {
        if self.page != Page::Settings {
            self.draft = self.prefs.clone();
            self.page = Page::Settings;
            self.picker = None;
            self.journal_open = false;
            self.notice = None;
            self.error = None;
            self.runtimes.edit_path = false;
            self.runtimes.major = None;
        }
        self.section = section;
        use iced::widget::operation;
        let reset = operation::snap_to("settings-form", operation::RelativeOffset::START);
        if section == Section::Java && self.runtimes.search.is_none() {
            return Task::batch([reset, self.scan_java(false)]);
        }
        reset
    }

    pub(super) fn select_java(&mut self, exe: PathBuf) -> Result<()> {
        let runtime = self
            .runtimes
            .rows
            .iter()
            .find(|r| r.exe == exe)
            .context("Повторите поиск Java")?;
        ensure!(
            runtime.compatible(self.editing_java()),
            "Эта Java не подходит для выбранной версии игры"
        );
        if self.editing_java().is_none() {
            self.runtimes.major = Some(runtime.major);
        }
        self.draft.set_java(runtime.major, runtime.path());
        self.runtimes.edit_path = false;
        self.error = None;
        self.notice = None;
        Ok(())
    }

    // Discovered external runtimes may be probed explicitly before saving,
    // even offline. Managed files always go through manifest verification.
    pub(super) fn draft_runtime(&self) -> Option<&Runtime> {
        self.runtimes.rows.iter().find(|r| {
            r.origin != Origin::Managed
                && Some(r.major) == self.editing_java()
                && r.compatible(self.editing_java())
                && r.path() == self.java_path()
        })
    }

    pub(super) fn probe_draft(&mut self) -> Result<Task<Message>> {
        let runtime = self.draft_runtime().context("Выберите найденную Java")?;
        let (exe, major) = (runtime.exe.clone(), runtime.major);
        let id = self.job_id + 1;
        Ok(self.job(
            Job::Probe,
            Task::perform(
                async move { game::probe_java(&exe, major).await.map(|()| exe) },
                move |result| Message::Probed(id, result),
            ),
        ))
    }

    // Only the official manifest supplies runtime URLs and destination paths.
    // These reference releases let users prepare the other major without
    // changing their Minecraft version or downloading its assets.
    pub(super) fn manage_java(&mut self, major: u32) -> Result<Task<Message>> {
        let current = self
            .plan
            .as_ref()
            .map(|p| &p.version.java_version)
            .filter(|j| j.major_version == major)
            .cloned();
        let id = match major {
            17 => "1.20.1",
            21 => "1.21.1",
            _ => "",
        };
        let reference = self
            .releases
            .iter()
            .find(|r| r.id == id && r.supported())
            .cloned();
        ensure!(
            current.is_some() || reference.is_some(),
            "Для установки Java обновите каталог Mojang"
        );
        self.progress = download::Progress::limited(self.prefs.download_mib);
        self.runtimes.installing = Some(major);
        self.journal.info("Проверка и установка Java от Mojang");
        let (http, root, progress) = (self.http.clone(), self.root.clone(), self.progress.clone());
        let job = self.job_id + 1;
        Ok(self.job(
            Job::Download(Target::Java),
            Task::perform(
                async move {
                    super::report(
                        async {
                            let runtime = match current {
                                Some(runtime) => runtime,
                                None => {
                                    catalog::version_info(
                                        &http,
                                        &reference.context("Не найден выпуск Mojang")?,
                                    )
                                    .await?
                                    .java_version
                                }
                            };
                            ensure!(
                                runtime.major_version == major,
                                "Версия Java в каталоге Mojang изменилась"
                            );
                            let (exe, files) = catalog::java_files(&http, &root, &runtime).await?;
                            download::install(&http, &root, &files, progress.clone()).await?;
                            progress.validating_java();
                            game::probe_java(&exe, major).await?;
                            Ok(exe)
                        }
                        .await,
                    )
                },
                move |result| Message::ManagedJava(job, result),
            ),
        ))
    }

    pub(super) fn finish_java(&mut self, result: super::Response<PathBuf>) -> Task<Message> {
        self.abort = None;
        self.job = None;
        self.library.checks.clear();
        let Some(major) = self.runtimes.installing.take() else {
            return Task::none();
        };
        match result {
            Ok(exe) => {
                self.verified_java = Some(exe);
                self.journal.success("Java от Mojang проверена");
                self.notice = Some(format!("Java {major} от Mojang готова к запуску"));
            }
            Err(error) => {
                self.verified_java = None;
                self.journal.error("Не удалось установить Java от Mojang");
                self.error = Some(error);
            }
        }
        self.scan_java(false)
    }

    pub(super) fn same_java(&self) -> bool {
        self.draft.java_path == self.prefs.java_path
            && self.draft.java_paths == self.prefs.java_paths
    }

    pub(super) fn active_java_path(&self) -> Option<String> {
        self.plan
            .as_ref()
            .filter(|p| {
                self.editing_java() == self.required_java()
                    && self.java_path() == self.prefs.java_for(p.version.java_version.major_version)
            })
            .map(|p| java::display_path(&p.java))
    }
}
