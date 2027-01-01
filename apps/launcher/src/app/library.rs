use super::{App, Job, Message, Page, Response, report};
use crate::{
    download::Estimate,
    installations::{self, Entry},
};
use anyhow::{Context, Result, ensure};
use iced::Task;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Refresh,
    Scanned(u64, Response<Vec<Entry>>),
    Choose(String),
    Check(String),
    Open(String),
    AskRemove(String),
    CancelRemove,
    ConfirmRemove(String),
    Removed(u64, String, Response<()>),
}

#[derive(Default)]
pub(super) struct Library {
    pub entries: Vec<Entry>,
    pub checks: HashMap<String, Estimate>,
    pub checking: Option<String>,
    pub confirm: Option<Entry>,
    pub scanning: bool,
    pub error: Option<String>,
    generation: u64,
}

impl Library {
    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }
}

impl App {
    pub(super) fn scan_library(&mut self) -> Task<Message> {
        let root = self.root.clone();
        self.library.generation += 1;
        let generation = self.library.generation;
        self.library.scanning = true;
        self.library.confirm = None;
        self.library.error = None;
        Task::perform(
            async move {
                report(
                    tokio::task::spawn_blocking(move || installations::scan(&root))
                        .await
                        .context("Не удалось прочитать список установок")
                        .and_then(|r| r),
                )
            },
            move |r| Message::Library(Action::Scanned(generation, r)),
        )
    }

    pub(super) fn handle_library(&mut self, action: Action) -> Result<Task<Message>> {
        match action {
            Action::Scanned(generation, result) => {
                if generation == self.library.generation {
                    self.library.scanning = false;
                    let recovering = std::mem::take(&mut self.recovery_pending);
                    match result {
                        Ok(entries) => {
                            if recovering
                                && self.page == Page::Home
                                && self.picker.is_none()
                                && entries
                                    .iter()
                                    .any(|e| e.state == installations::State::Interrupted)
                            {
                                self.page = Page::Library;
                                let note = "Установка прервалась. Нажмите «Продолжить», чтобы проверить файлы и докачать недостающие.";
                                self.journal.info(note);
                                self.notice = Some(note.into());
                            }
                            // Switching tabs must not hide a failed integrity check.
                            let previous = &self.library.entries;
                            self.library.checks.retain(|id, _| {
                                previous.iter().find(|e| &e.id == id)
                                    == entries.iter().find(|e| &e.id == id)
                            });
                            self.library.entries = entries;
                        }
                        Err(err) => {
                            self.library.entries.clear();
                            self.library.checks.clear();
                            self.library.error = Some(err);
                        }
                    }
                }
            }
            Action::Removed(id, version, result) => {
                if self.job == Some(Job::Removing) && self.job_id == id {
                    self.job = None;
                    match result {
                        Ok(()) => {
                            self.notice = Some(format!(
                                "Клиент {version} удалён. Миры и настройки сохранены"
                            ))
                        }
                        Err(err) => self.error = Some(err),
                    }
                    return Ok(self.scan_library());
                }
            }
            _ if self.page != Page::Library || self.library.scanning => (),
            Action::CancelRemove => self.library.confirm = None,
            Action::ConfirmRemove(version) => {
                let Some(entry) = self.library.confirm.take().filter(|e| e.id == version) else {
                    return Ok(Task::none());
                };
                ensure!(
                    self.library.find(&version) == Some(&entry),
                    "Обновите список версий"
                );
                self.job = Some(Job::Removing);
                self.job_id += 1;
                self.notice = None;
                self.error = None;
                let id = self.job_id;
                let root = self.root.clone();
                return Ok(Task::perform(
                    async move {
                        report(
                            tokio::task::spawn_blocking(move || {
                                installations::uninstall(&root, &entry)
                            })
                            .await
                            .context("Удаление прервано")
                            .and_then(|r| r),
                        )
                    },
                    move |result| Message::Library(Action::Removed(id, version, result)),
                ));
            }
            _ if self.library.confirm.is_some() => (),
            Action::Refresh => {
                self.picker = None;
                self.notice = None;
                self.error = None;
                return Ok(self.scan_library());
            }
            Action::Open(id) => {
                let entry = self.library.find(&id).context("Обновите список версий")?;
                let folder = installations::open_folder(&self.root, &entry.id)?;
                open::that_detached(folder)?;
            }
            Action::Choose(id) => {
                if self.picker.is_none()
                    && self.library.find(&id).is_some()
                    && (!self.loading || self.releases.iter().any(|r| r.id == id))
                {
                    return self.select_version(id);
                }
            }
            Action::Check(id) => {
                ensure!(self.library.find(&id).is_some(), "Обновите список версий");
                return self.inspect(&id);
            }
            Action::AskRemove(id) => {
                self.picker = None;
                self.library.confirm = self.library.find(&id).cloned();
            }
        }
        Ok(Task::none())
    }
}
