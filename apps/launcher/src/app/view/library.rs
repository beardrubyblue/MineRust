use super::*;
use crate::app::library::Action;
use crate::installations::{Entry, State};
use iced::widget::column;

impl App {
    fn installing_game(&self) -> bool {
        matches!(
            self.job,
            Some(Job::Download(Target::Play | Target::Install))
        )
    }

    pub(super) fn local_status(&self, entry: &Entry) -> (&'static str, Color) {
        if self.installing_game() && entry.id == self.prefs.version {
            return ("Устанавливается", GOLD);
        }
        if self.library.checking.as_ref() == Some(&entry.id) {
            return ("Проверяем…", GOLD);
        }
        if entry.state != State::Interrupted
            && let Some(check) = self.library.checks.get(&entry.id)
        {
            return if check.missing == 0 {
                ("Проверена", OK)
            } else {
                ("Нужно восстановить", GOLD)
            };
        }
        match entry.state {
            State::Installed => ("Установлена", OK),
            State::Unverified => ("Нужна проверка", GOLD),
            State::Incomplete => ("Нужно восстановить", GOLD),
            State::Interrupted => ("Установка не завершена", GOLD),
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
                row![icon(glyph, 21.), text(title).size(18).font(BOLD)]
                    .spacing(11)
                    .align_y(Center),
            )
            .center(Fill),
        )
        .style(primary)
        .height(54)
        .width(196)
        .on_press_maybe(enabled.then_some(action));
        let info: Ui = if let Some(plan) = &self.plan {
            let size = match self.library.checks.get(&self.prefs.version) {
                Some(check) => format!("Скачать {}", format_size(check.bytes)),
                None => format!("Всего {}", format_size(plan.size())),
            };
            column![
                text(format!(
                    "Java {} x64",
                    plan.version.java_version.major_version
                ))
                .size(17)
                .font(MED),
                text(size).size(14).color(color!(0xd8dfea))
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
        let body = row![
            self.version_button(),
            space().width(25),
            info,
            space::horizontal(),
            action
        ]
        .align_y(Center);
        let art = image(self.landscape.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Cover);
        let shade = color!(0x0c1220);
        let overlay = container(body)
            .center_y(Fill)
            .width(Fill)
            .padding(padding::horizontal(EDGE))
            .style(move |_| container::Style {
                background: Some(
                    gradient::Linear::new(Degrees(90.))
                        .add_stop(0., shade.scale_alpha(0.92))
                        .add_stop(0.43, shade.scale_alpha(0.81))
                        .add_stop(0.68, shade.scale_alpha(0.24))
                        .add_stop(1., shade.scale_alpha(0.6))
                        .into(),
                ),
                ..Default::default()
            });
        stack![space().height(Fill).width(Fill), art, overlay]
            .width(Fill)
            .height(132)
            .clip(true)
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
                text(&entry.id).size(18).font(BOLD),
                dot(color),
                text(state).size(14).font(MED).color(color)
            ]
            .align_y(Center)
            .spacing(10),
            text(size).size(14).color(MUTED)
        ]
        .spacing(4);
        let choose: Ui = if here {
            container(
                row![
                    accent(TICK, 16.),
                    text("Выбрана").size(14).font(MED).color(GOLD)
                ]
                .align_y(Center)
                .spacing(7),
            )
            .center_x(105)
            .into()
        } else {
            button(text("Выбрать").size(14).center().width(Fill).font(MED))
                .width(105)
                .padding([10, 14])
                .style(control)
                .on_press_maybe(release.filter(|_| idle).cloned().map(Message::Select))
                .into()
        };
        let check = button(
            row![icon(SHIELD, 17.), text("Проверить").size(14).font(MED)]
                .align_y(Center)
                .spacing(7),
        )
        .padding([10, 14])
        .style(control)
        .on_press_maybe(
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
                icon(LAND, 42.),
                space().width(14),
                details,
                space::horizontal(),
                choose,
                space().width(10),
                check,
                space().width(12),
                tool(
                    FOLDER,
                    "Открыть папку версии",
                    Action::Open(entry.id.clone())
                ),
                tool(TRASH, "Удалить клиент", Action::AskRemove(entry.id.clone()))
            ]
            .align_y(Center),
        )
        .padding([17, 18])
        .width(Fill)
        .style(move |theme| {
            let mut style = panel(theme);
            if here {
                style.border.color = color!(0x69513c);
            }
            style
        })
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
        .on_press_maybe(
            (self.job.is_none() && !self.library.scanning)
                .then_some(Message::Library(Action::Refresh)),
        );
        let title = row![
            text("Мои версии").size(26).font(BOLD),
            text(self.library.entries.len().to_string())
                .size(19)
                .font(MED)
                .color(MUTED),
            space::horizontal(),
            refresh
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
                    "Выберите выпуск выше и нажмите «Установить». Для установки нужен аккаунт Microsoft с доступом к игре.",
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
            scrollable(
                column(self.library.entries.iter().map(|e| self.library_row(e)))
                    .spacing(10)
                    .padding(padding::horizontal(EDGE).bottom(18)),
            )
            .height(Fill)
            .into()
        };
        let body = column![
            self.install_strip(),
            container(title).padding(padding::left(EDGE).right(EDGE - 10.).top(21).bottom(14)),
            list
        ]
        .height(Fill);
        self.with_picker(body.into())
    }
}
