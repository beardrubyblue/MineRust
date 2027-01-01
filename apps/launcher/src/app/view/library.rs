use super::*;
use crate::app::library::Action;
use crate::installations::{Entry, State};
use iced::widget::column;

fn check_files(id: String, message: Option<Message>) -> Ui<'static> {
    hint(
        container(
            button(icon(SHIELD, 19.))
                .padding(10)
                .style(ghost)
                .on_press_maybe(message),
        )
        .id(id),
        "Проверить файлы",
    )
}

impl App {
    fn installing_game(&self) -> bool {
        matches!(
            self.job,
            Some(Job::Download(Target::Play | Target::Install))
        )
    }

    pub(super) fn local_status(&self, entry: &Entry) -> (&'static str, Color) {
        if self.installing_game() && entry.id == self.prefs.version {
            return ("Устанавливается", WARN);
        }
        if self.library.checking.as_ref() == Some(&entry.id) {
            return ("Проверяем…", WARN);
        }
        if entry.state != State::Interrupted
            && let Some(check) = self.library.checks.get(&entry.id)
        {
            return if check.missing == 0 {
                ("Проверена", OK)
            } else {
                ("Нужно восстановить", WARN)
            };
        }
        match entry.state {
            State::Installed => ("Установлена", OK),
            State::Unverified => ("Нужна проверка", WARN),
            State::Incomplete => ("Нужно восстановить", WARN),
            State::Interrupted => ("Установка не завершена", WARN),
        }
    }

    fn install_strip(&self) -> Ui<'_> {
        let local = self.library.find(&self.prefs.version);
        let ready = local.is_some_and(|entry| {
            self.library
                .checks
                .get(&entry.id)
                .map_or(entry.state == State::Installed, |check| check.missing == 0)
        });
        let (glyph, title, action) = if self.job == Some(Job::Starting) {
            (PLAY, "Запуск…", Message::Play)
        } else if self.job == Some(Job::Game) {
            (PLAY, "Игра запущена", Message::Play)
        } else if self.installing_game() {
            (DOWNLOAD, "Установка…", Message::InstallVersion)
        } else if self.plan.is_none() && !self.loading {
            (RELOAD, "Повторить", Message::Reload)
        } else if local.is_some_and(|e| e.state == State::Interrupted) {
            (DOWNLOAD, "Продолжить", Message::InstallVersion)
        } else if ready {
            (PLAY, "Играть", Message::Play)
        } else if local.is_some() {
            (DOWNLOAD, "Восстановить", Message::InstallVersion)
        } else {
            (DOWNLOAD, "Установить", Message::InstallVersion)
        };
        let enabled = self.job.is_none() && !self.library.scanning && !self.loading;
        let action = button(
            container(
                row![icon(glyph, 17.), text(title).size(15).font(MED)]
                    .spacing(11)
                    .align_y(Center),
            )
            .center(Fill),
        )
        .style(primary)
        .height(44)
        .width(170)
        .on_press_maybe(enabled.then_some(action));
        let info: Ui = if let Some(plan) = &self.plan {
            let size = match self.library.checks.get(&self.prefs.version) {
                Some(check) if check.bytes == 0 => "Без загрузки".into(),
                Some(check) => format!("Скачать {}", format_size(check.bytes)),
                None => format!("Всего {}", format_size(plan.size())),
            };
            column![
                text(format!(
                    "Java {} x64",
                    plan.version.java_version.major_version
                ))
                .size(15)
                .font(MED),
                text(size).size(13).color(MUTED)
            ]
            .spacing(4)
            .into()
        } else {
            text(if self.loading {
                "Получаем данные…"
            } else {
                "Каталог недоступен"
            })
            .size(15)
            .into()
        };
        let mut body = row![
            self.version_summary(),
            space().width(32),
            divider(32.),
            space().width(24),
            info,
            space::horizontal()
        ]
        .align_y(Center);
        // Installed releases already have a check icon in their own row.
        if local.is_none() {
            let inspect = (enabled && self.plan.is_some()).then_some(Message::Inspect);
            body = body
                .push(check_files("check-selected".into(), inspect))
                .push(space().width(10));
        }
        let body = body.push(action);
        column![
            separator(),
            container(body)
                .height(94)
                .width(Fill)
                .padding(padding::horizontal(EDGE))
                .align_y(Center),
            separator()
        ]
        .into()
    }
    fn library_row<'a>(&'a self, entry: &'a Entry) -> Ui<'a> {
        let idle = self.job.is_none() && !self.library.scanning;
        let here = entry.id == self.prefs.version;
        let release = self.releases.iter().find(|r| r.id == entry.id);
        let (state, color) = self.local_status(entry);
        let size = if entry.bytes > 0 {
            format!("Клиент {}", format_size(entry.bytes))
        } else {
            "Клиент отсутствует".into()
        };
        let size = match entry.java() {
            Some(java) => format!("Java {java}  ·  {size}"),
            None => size,
        };
        let details = column![
            row![
                text(&entry.id).size(16).font(MED),
                dot(color),
                text(state).size(14).font(MED).color(color)
            ]
            .align_y(Center)
            .spacing(10),
            text(size).size(13).color(MUTED)
        ]
        .spacing(4);
        let mut content = row![icon(GRASS, 36.), details, space::horizontal()]
            .align_y(Center)
            .spacing(14);
        if here {
            content = content.push(
                row![
                    accent(TICK, 16.),
                    text("Выбрана").size(14).font(MED).color(FG)
                ]
                .align_y(Center)
                .spacing(7),
            );
        }
        let choose = button(content)
            .width(Fill)
            .padding([12, 14])
            .style(move |theme, status| {
                let mut style = ghost(theme, status);
                style.text_color = FG;
                if here {
                    style.background = Some(SUBTLE.into());
                }
                style
            })
            .on_press_maybe(
                (idle && !here && (!self.loading || release.is_some()))
                    .then(|| Message::Library(Action::Choose(entry.id.clone()))),
            );
        let check = check_files(
            format!("check-{}", entry.id),
            (idle && release.is_some_and(|r| r.supported()))
                .then(|| Message::Library(Action::Check(entry.id.clone()))),
        );
        let tool = |symbol: &str, caption: &'static str, action: Action| {
            hint(
                button(icon(symbol, 19.))
                    .padding(10)
                    .style(ghost)
                    .on_press_maybe(idle.then_some(Message::Library(action))),
                caption,
            )
        };
        container(
            row![
                choose,
                space().width(8),
                check,
                tool(
                    FOLDER,
                    "Открыть папку версии",
                    Action::Open(entry.id.clone())
                ),
                tool(TRASH, "Удалить клиент", Action::AskRemove(entry.id.clone()))
            ]
            .spacing(2)
            .align_y(Center),
        )
        .padding([5, 8])
        .width(Fill)
        .into()
    }

    fn confirm_remove(&self, entry: &Entry) -> Ui<'_> {
        let title = format!("Удалить клиент {}?", entry.id);
        let note = if entry.bytes > 0 {
            format!(
                "MineRust удалит client.jar ({}) и запись об установке.",
                format_size(entry.bytes)
            )
        } else {
            "MineRust удалит запись об установке и остаток файла клиента, если он есть.".into()
        };
        let remove = button(text("Удалить клиент").font(BOLD).size(15))
            .padding([11, 20])
            .style(|theme, status| button::Style {
                background: Some(
                    if status == button::Status::Hovered {
                        color!(0xffb6ac)
                    } else {
                        ERROR
                    }
                    .into(),
                ),
                ..primary(theme, status)
            })
            .on_press(Message::Library(Action::ConfirmRemove(entry.id.clone())));
        let dialog = column![
            row![icon(TRASH, 24.), text(title).size(24).font(BOLD)]
                .spacing(12)
                .align_y(Center),
            text(note).size(16),
            text("Миры, настройки игры, скриншоты, общие библиотеки и Java останутся на диске.")
                .size(15)
                .color(MUTED),
            row![
                space::horizontal(),
                action("Отмена", Message::Library(Action::CancelRemove), false),
                remove
            ]
            .spacing(12)
            .align_y(Center)
        ]
        .spacing(18);
        container(container(dialog).padding(27).style(panel).width(540))
            .center(Fill)
            .into()
    }

    pub(super) fn library_view(&self) -> Ui<'_> {
        if let Some(entry) = &self.library.confirm {
            return self.confirm_remove(entry);
        }
        if let Some(picker) = &self.picker {
            let catalog = column![
                row![
                    text("Каталог версий").size(23).font(BOLD),
                    space::horizontal(),
                    action("К моим версиям", Message::DismissVersions, false),
                ]
                .align_y(Center),
                container(self.versions(picker))
                    .padding(14)
                    .style(panel)
                    .height(Fill),
            ]
            .spacing(15);
            return container(catalog)
                .padding(padding::horizontal(EDGE).vertical(20))
                .height(Fill)
                .into();
        }
        let idle = self.job.is_none() && !self.library.scanning;
        let refresh = button(
            row![
                icon(RELOAD, 17.),
                text("Обновить список").font(MED).size(14)
            ]
            .spacing(9)
            .align_y(Center),
        )
        .style(ghost)
        .padding([9, 10])
        .on_press_maybe(idle.then_some(Message::Library(Action::Refresh)));
        let add = button(
            row![icon(PLUS, 17.), text("Добавить версию").font(MED).size(14)]
                .spacing(8)
                .align_y(Center),
        )
        .padding([9, 12])
        .style(control)
        .on_press_maybe((idle && !self.releases.is_empty()).then_some(Message::ToggleVersions));
        let title = row![
            text("Мои версии").size(23).font(BOLD),
            space::horizontal(),
            refresh,
            add
        ]
        .align_y(Center)
        .spacing(12);
        let list: Ui = if let Some(error) = &self.library.error {
            container(text(error).color(ERROR)).center(Fill).into()
        } else if self.library.entries.is_empty() {
            let (title, details) = if self.library.scanning {
                ("Проверяем папку версий…", "")
            } else if self.installing_game() {
                (
                    "Установка Minecraft",
                    "Версия появится здесь после установки. Ход загрузки виден внизу окна.",
                )
            } else {
                (
                    "Нет установленных версий",
                    "Нажмите «Добавить версию», выберите выпуск и нажмите «Установить». Для установки нужен аккаунт Microsoft с доступом к игре.",
                )
            };
            container(
                column![
                    icon(LIBRARY, 38.),
                    text(title).size(19).font(MED),
                    text(details).center().width(430).size(15).color(MUTED)
                ]
                .align_x(Center)
                .spacing(10),
            )
            .center(Fill)
            .into()
        } else {
            let mut rows = column![];
            for (index, entry) in self.library.entries.iter().enumerate() {
                if index > 0 {
                    rows = rows.push(separator());
                }
                rows = rows.push(self.library_row(entry));
            }
            scrollable(
                container(container(rows).style(panel).width(Fill))
                    .padding(padding::horizontal(EDGE).bottom(20)),
            )
            .height(Fill)
            .into()
        };
        let body = column![
            self.install_strip(),
            container(title).padding(padding::horizontal(EDGE).top(18).bottom(14)),
            list
        ]
        .height(Fill);
        body.into()
    }
}
