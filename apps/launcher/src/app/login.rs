use super::{Account, App, Job, Lease, Message, Page, Target, auth};
use anyhow::Result;
use iced::{Task, futures::SinkExt};
use std::sync::Arc;

pub(super) enum AfterLogin {
    Install(Target),
    // Keep ownership of the verified version until launch, cancellation or failure.
    Launch(Arc<Lease>),
}

#[derive(Clone, Debug)]
pub(super) struct Failure {
    message: String,
    temporary: bool,
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self {
            temporary: error.is::<auth::Temporary>(),
            message: error.to_string(),
        }
    }
}

pub(super) type Outcome = Result<Option<Arc<Account>>, Failure>;

pub(super) struct Retry {
    pub restore: bool,
    target: Option<Target>,
    plan_id: u64,
}

pub(super) struct Login {
    pub step: auth::Step,
    pub retry: Option<Retry>,
    profile: Option<String>,
    pub after: Option<AfterLogin>,
}

impl Default for Login {
    fn default() -> Self {
        Self {
            step: auth::Step::Browser,
            retry: None,
            profile: None,
            after: None,
        }
    }
}

impl App {
    pub(super) fn sign_in(
        &mut self,
        interactive: bool,
        after: Option<AfterLogin>,
    ) -> Task<Message> {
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
        let (job, step) = if interactive {
            self.journal.info("Ожидаем вход в браузере Microsoft");
            (Job::Login, auth::Step::Browser)
        } else {
            (Job::Restore, auth::Step::Refresh)
        };
        self.login = Login {
            step,
            retry: None,
            profile: self.account.as_ref().map(|account| account.uuid.clone()),
            after,
        };
        // Six steps at most, plus the final result. Only fixed labels reach the journal.
        self.job(
            job,
            Task::stream(iced::stream::channel(8, async move |mut sender| {
                let result = auth::login(&http, &client_id, interactive, |step| {
                    let _ = sender.try_send(Message::LoginStep(id, step));
                })
                .await;
                let _ = sender
                    .send(Message::SignedIn(
                        id,
                        result.map(|a| a.map(Arc::new)).map_err(Failure::from),
                    ))
                    .await;
            })),
        )
    }

    pub(super) fn login_for(&mut self, target: Target) -> Task<Message> {
        let after = Some(AfterLogin::Install(target));
        if let Some(retry) = &self.login.retry {
            return self.continue_login(!retry.restore, after);
        }
        self.sign_in(self.account.is_none(), after)
    }

    pub(super) fn retry_login(&mut self) -> Task<Message> {
        let Some(retry) = self.login.retry.take() else {
            return Task::none();
        };
        // Release the lease on failure. An explicit retry rechecks the files
        // and reacquires the lock before it can ever launch a JVM.
        let after = retry
            .target
            .filter(|_| self.plan_id == retry.plan_id && self.plan.is_some())
            .map(AfterLogin::Install);
        self.continue_login(!retry.restore, after)
    }

    fn continue_login(&mut self, interactive: bool, after: Option<AfterLogin>) -> Task<Message> {
        let profile = self.login.profile.take();
        let task = self.sign_in(interactive, after);
        self.login.profile = profile;
        task
    }

    pub(super) fn finish_login(&mut self, result: Outcome) -> Result<Task<Message>> {
        self.abort = None;
        let was_restore = self.job.take() == Some(Job::Restore);
        let after = self.login.after.take();
        self.account = None;
        let retry = |restore| {
            Some(Retry {
                restore,
                target: after.as_ref().map(|action| match action {
                    AfterLogin::Install(target) => *target,
                    AfterLogin::Launch(_) => Target::Play,
                }),
                plan_id: self.plan_id,
            })
        };
        let account = match result {
            Err(error) => {
                self.login.retry = retry(was_restore && error.temporary);
                self.journal.error(self.login.step.failure_notice());
                let (step, _) = self.login.step.status();
                anyhow::bail!("Вход · шаг {step} из 6. {}", error.message)
            }
            Ok(None) if was_restore && matches!(after, Some(AfterLogin::Install(_))) => {
                return Ok(self.continue_login(true, after));
            }
            Ok(None) if after.is_none() => return Ok(Task::none()),
            Ok(None) => {
                self.login.retry = retry(false);
                self.journal.error("Сохранённая сессия отсутствует");
                anyhow::bail!("Войдите заново. Проверенные файлы сохранены.")
            }
            Ok(Some(account)) => account,
        };
        if account.needs_refresh() {
            self.login.retry = retry(false);
            self.journal.error("Сервис вернул слишком короткую сессию");
            anyhow::bail!("Не удалось продлить сессию Minecraft. Повторите вход.")
        }
        let changed = self
            .login
            .profile
            .take()
            .is_some_and(|id| id != account.uuid);
        self.account = Some(account);
        self.journal.success("Профиль и право на игру подтверждены");
        if changed && after.is_some() {
            self.journal
                .error("Профиль изменился. Автоматический запуск остановлен");
            anyhow::bail!("Профиль Minecraft изменился. Проверьте аккаунт и повторите действие.")
        }
        match after {
            None => Ok(Task::none()),
            Some(AfterLogin::Install(target)) => Ok(self.install(target)),
            Some(AfterLogin::Launch(lease)) => self.launch_verified(lease),
        }
    }
}
