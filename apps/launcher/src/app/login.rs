use super::{Account, App, Job, Lease, Message, Page, Response, Target, auth, report};
use anyhow::Result;
use iced::{Task, futures::SinkExt};
use std::sync::Arc;

pub(super) enum AfterLogin {
    Install(Target),
    // Keep ownership of the verified version until launch, cancellation or failure.
    Launch(Arc<Lease>),
}

pub(super) struct Login {
    pub step: auth::Step,
    pub failed: bool,
    pub after: Option<AfterLogin>,
}

impl Default for Login {
    fn default() -> Self {
        Self {
            step: auth::Step::Browser,
            failed: false,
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
            failed: false,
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
                        report(result.map(|a| a.map(Arc::new))),
                    ))
                    .await;
            })),
        )
    }

    pub(super) fn finish_login(
        &mut self,
        result: Response<Option<Arc<Account>>>,
    ) -> Result<Task<Message>> {
        self.abort = None;
        let was_restore = self.job.take() == Some(Job::Restore);
        let after = self.login.after.take();
        let previous = self.account.take();
        let account = match result {
            Err(message) => {
                self.login.failed = true;
                self.journal.error(self.login.step.failure_notice());
                let (step, _) = self.login.step.status();
                anyhow::bail!("Вход · шаг {step} из 6. {message}")
            }
            Ok(None) if was_restore && matches!(after, Some(AfterLogin::Install(_))) => {
                self.account = previous;
                return Ok(self.sign_in(true, after));
            }
            Ok(None) if after.is_none() => return Ok(Task::none()),
            Ok(None) => {
                self.login.failed = true;
                self.journal.error("Сохранённая сессия отсутствует");
                anyhow::bail!("Войдите заново. Проверенные файлы сохранены.")
            }
            Ok(Some(account)) => account,
        };
        if account.needs_refresh() {
            self.login.failed = true;
            self.journal.error("Сервис вернул слишком короткую сессию");
            anyhow::bail!("Не удалось продлить сессию Minecraft. Повторите вход.")
        }
        let changed = previous.is_some_and(|old| old.uuid != account.uuid);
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
