use super::{App, Job, Message, Target, login::AfterLogin};
use crate::{
    catalog::Plan,
    download::{self, Progress},
    game,
    installations::Lease,
};
use anyhow::{Context, Result};
use iced::{Task, futures::SinkExt};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::process::Child;

type Installed = Result<Option<Arc<Lease>>, Arc<anyhow::Error>>;

impl App {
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
        if target != Target::Java {
            match &self.account {
                None => return self.sign_in(true, Some(AfterLogin::Install(target))),
                Some(account) if account.needs_refresh() => {
                    return self.sign_in(false, Some(AfterLogin::Install(target)));
                }
                _ => {}
            }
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
        Ok(self.start(
            lease,
            async move { game::start(&plan, &prefs, &account).await },
        ))
    }

    // One non-cancellable task owns both the child and the lease. Never pass a
    // Command, an account, console bytes or the process handle through iced.
    pub(super) fn start(
        &mut self,
        lease: Arc<Lease>,
        spawn: impl Future<Output = Result<Child, game::Failure>> + Send + 'static,
    ) -> Task<Message> {
        self.job_id += 1;
        let id = self.job_id;
        self.job = Some(Job::Starting);
        #[cfg(windows)]
        crate::desktop::playing(true);
        self.journal.success("Java и файлы игры проверены");
        self.journal.info("Запуск процесса игры");
        Task::stream(iced::stream::channel(2, async move |mut sender| {
            let result = match spawn.await {
                Err(failure) => Err(failure),
                Ok(child) => {
                    let _ = sender.send(Message::Spawned(id)).await;
                    game::monitor(child).await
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
