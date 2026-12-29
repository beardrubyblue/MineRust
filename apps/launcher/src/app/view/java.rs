use super::*;
use crate::java::{Origin, Runtime, Source};
use iced::widget::column;

fn small<'a>(name: impl Into<String>, message: Option<Message>) -> Ui<'a> {
    button(text(name.into()).font(MED).size(14))
        .style(control)
        .padding([8, 14])
        .on_press_maybe(message)
        .into()
}

impl App {
    fn java_choice(&self) -> Ui<'_> {
        let path = self.java_path();
        let editing_major = self.editing_java();
        let current = editing_major == self.required_java();
        let same = editing_major.is_none_or(|major| path == self.prefs.java_for(major));
        let automatic = path.trim().is_empty();
        let active = self.plan.as_ref().filter(|_| current && same);
        let local = self.draft_runtime();
        let verified = active.is_some_and(|p| self.verified_java.as_ref() == Some(&p.java))
            || local.is_some_and(|r| self.verified_java.as_ref() == Some(&r.exe));
        let present = verified
            || active.is_some_and(|p| {
                matches!(
                    &p.java_source,
                    Source::System(_) | Source::Managed { present: true, .. }
                )
            });
        let install = automatic && !present;
        let note = match active.map(|p| &p.java_source) {
            _ if !same && verified => "Java проверена. Сохраните выбор для запуска игры.".into(),
            _ if !same && local.is_some() => "Выбрана вручную. Проверка запустит java.exe.".into(),
            _ if !same && automatic => "Сохраните настройки для автоматического выбора.".into(),
            _ if !same => "Сохраните выбор перед проверкой Java.".into(),
            _ if verified => "Java проверена и готова к запуску.".into(),
            _ if !current && automatic => "Автовыбор для этой версии Java.".into(),
            _ if !current => "Для этой версии сохранён отдельный путь.".into(),
            Some(Source::System(version)) => format!("Автовыбор · Системная Java {version} x64"),
            Some(Source::Managed { .. }) if present => {
                "Java от Mojang найдена в папке MineRust.".into()
            }
            Some(Source::Managed { other, .. }) if !other.is_empty() => format!(
                "Найдена Java {}. Подходящую версию установит MineRust.",
                other[0]
            ),
            Some(Source::Managed { .. }) => "Подходящая Java установится при запуске игры.".into(),
            Some(Source::Manual) => "Используется выбранный java.exe.".into(),
            _ if self.loading => "Уточняем требования игры…".into(),
            _ => "Для проверки совместимости обновите каталог Mojang.".into(),
        };
        let mut majors = vec![17, 21];
        majors.extend(self.required_java());
        majors.extend(
            self.draft
                .java_paths
                .keys()
                .filter_map(|s| s.parse::<u32>().ok()),
        );
        majors.extend(editing_major);
        majors.sort_unstable();
        majors.dedup();
        let mut title = row![].spacing(5).align_y(Center);
        for major in majors {
            let selected = Some(major) == editing_major;
            title = title.push(
                button(text(format!("Java {major}")).size(14).font(MED))
                    .padding([6, 10])
                    .style(if selected { primary } else { control })
                    .on_press_maybe(self.job.is_none().then_some(Message::EditMajor(major))),
            );
        }
        let title = iced::widget::scrollable(title).direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(3).scroller_width(3),
        ));
        let check = small(
            if install {
                "Установить Java"
            } else {
                "Проверить Java"
            },
            if self.job.is_some() {
                None
            } else if active.is_some() {
                Some(Message::InstallJava)
            } else {
                local.map(|_| Message::ProbeJava)
            },
        );
        let editing = self.runtimes.edit_path;
        let mut actions = row![].spacing(6).align_y(Center);
        if !path.is_empty() {
            actions = actions.push(
                button(text("Выбирать автоматически").size(13).font(MED))
                    .style(ghost)
                    .padding([7, 9])
                    .on_press_maybe(self.job.is_none().then_some(Message::AutoJava)),
            );
        }
        if current || local.is_some() {
            actions = actions.push(check);
        }
        let requirement = match editing_major {
            Some(major) if current => {
                format!("Minecraft {}  ·  Java {major} x64", self.prefs.version)
            }
            Some(major) => format!("Для версий Minecraft на Java {major} x64"),
            None => "Выберите версию Java".into(),
        };
        let info = column![
            text(requirement).size(14).font(MED),
            text(note).size(13).color(if verified { OK } else { MUTED })
        ]
        .width(Fill)
        .spacing(6);
        let mut body = column![title, row![info, actions].spacing(12).align_y(Center)].spacing(10);
        if editing {
            body = body.push(
                text_input("Полный путь к java.exe", path)
                    .id("java-path")
                    .style(input)
                    .padding(10)
                    .size(14)
                    .on_input_maybe(self.job.is_none().then_some(Message::EditJava)),
            );
        } else if !path.is_empty() && !self.runtimes.rows.iter().any(|r| r.path() == path) {
            body = body.push(
                text(path)
                    .size(13)
                    .color(MUTED)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
        body.into()
    }
    fn runtime_row(&self, runtime: &Runtime, active: Option<&str>) -> Ui<'_> {
        let path = runtime.path();
        let saved = self.draft.java_for(runtime.major) == path;
        let selected = if self.java_path().is_empty() {
            active == Some(path.as_str())
        } else {
            path == self.java_path()
        };
        let compatible = runtime.compatible(self.editing_java());
        let source = match runtime.origin {
            Origin::Managed => "MineRust",
            Origin::System => "Система",
            Origin::External if path.to_lowercase().contains("prismlauncher") => {
                "Prism Launcher · вручную"
            }
            Origin::External => "Внешняя · вручную",
        };
        let details = column![
            row![
                dot(if compatible { OK } else { MUTED }),
                text(format!("Java {}  ·  {}", runtime.version, runtime.arch))
                    .size(15)
                    .font(MED),
                badge(source)
            ]
            .align_y(Center)
            .spacing(9),
            text(path)
                .size(13)
                .wrapping(text::Wrapping::WordOrGlyph)
                .color(MUTED)
        ]
        .width(Fill)
        .spacing(4);
        let choice: Ui = if !compatible {
            if runtime.arch == "x64" && saved {
                text("Сохранена").color(MUTED).size(14).into()
            } else {
                label("Не подходит").into()
            }
        } else if selected {
            text(if self.java_path().is_empty() {
                "Автовыбор"
            } else {
                "Выбрана"
            })
            .size(14)
            .font(MED)
            .color(OK)
            .into()
        } else {
            small(
                "Выбрать",
                self.job
                    .is_none()
                    .then(|| Message::SelectJava(runtime.exe.clone())),
            )
        };
        row![details, choice].spacing(14).align_y(Center).into()
    }

    pub(super) fn java_settings(&self) -> Ui<'_> {
        let manager = &self.runtimes;
        let count = manager.rows.len();
        let idle = self.job.is_none();
        let stopped = manager.search.is_none();
        let busy = !stopped && manager.full;
        let scan = if busy {
            small("Остановить", Some(Message::StopScan))
        } else {
            button(
                row![accent(FIND, 15.), text("Поиск на ПК").font(MED).size(14)]
                    .align_y(Center)
                    .spacing(7),
            )
            .style(control)
            .padding([8, 12])
            .on_press_maybe((idle && stopped).then_some(Message::ScanDisks))
            .into()
        };
        let rescan = button(
            row![icon(RELOAD, 15.), text("Быстрый поиск").size(13).font(MED)]
                .align_y(Center)
                .spacing(7),
        )
        .style(ghost)
        .padding(8)
        .on_press_maybe((idle && stopped).then_some(Message::RescanJava));
        let status = match &manager.search {
            Some(worker) if manager.full => format!("Проверено папок · {}", worker.count()),
            Some(_) => "Проверяем системные папки…".into(),
            None if count == 0 && !manager.full => {
                "Проверьте остальные диски или укажите путь вручную.".into()
            }
            None => manager.status.clone().unwrap_or_default(),
        };
        let mut list = column![
            row![
                text("Локальные среды").font(MED).size(16),
                badge(count.to_string()),
                space::horizontal(),
                rescan,
                scan
            ]
            .align_y(Center)
            .spacing(10)
        ]
        .spacing(9);
        let active = self.active_java_path();
        for runtime in &manager.rows {
            list = list
                .push(separator())
                .push(self.runtime_row(runtime, active.as_deref()));
        }
        let path = button(
            text(if manager.edit_path {
                "Скрыть путь"
            } else {
                "Указать путь"
            })
            .size(13)
            .font(MED),
        )
        .style(ghost)
        .padding([5, 8])
        .on_press_maybe((idle && self.editing_java().is_some()).then_some(Message::ToggleJavaPath));
        list =
            list.push(row![text(status).size(13).color(MUTED).width(Fill), path].align_y(Center));
        let open = manager.show_downloads;
        let toggle = button(
            row![
                icon(CUP, 17.),
                text("Java от Mojang").size(14).font(MED),
                space::horizontal(),
                icon(if open { UP } else { DOWN }, 16.)
            ]
            .align_y(Center)
            .spacing(9),
        )
        .padding([9, 14])
        .style(ghost)
        .on_press_maybe(idle.then_some(Message::ToggleJavaDownloads));
        let mut official = column![toggle].spacing(6);
        if open {
            let mut versions = vec![17, 21];
            if let Some(major) = self.required_java()
                && !versions.contains(&major)
            {
                versions.push(major);
            }
            let mut actions = row![].align_y(Center).spacing(8);
            for major in versions {
                let present = manager
                    .rows
                    .iter()
                    .any(|r| r.major == major && r.origin == Origin::Managed);
                let name = if present {
                    "Восстановить"
                } else {
                    "Установить"
                };
                actions = actions.push(small(
                    format!("{name} Java {major}"),
                    self.job.is_none().then_some(Message::ManageJava(major)),
                ));
            }
            official = official.push(
                container(
                    row![
                        text("Установка в папку MineRust")
                            .size(13)
                            .color(MUTED)
                            .width(Fill),
                        actions
                    ]
                    .spacing(10)
                    .align_y(Center),
                )
                .padding(padding::horizontal(14).bottom(14)),
            );
        }
        column![
            container(self.java_choice())
                .style(panel)
                .padding([14, 18])
                .width(Fill),
            container(list)
                .style(panel)
                .padding(padding::horizontal(18).top(12).bottom(8))
                .width(Fill),
            container(official).style(panel).padding(3).width(Fill),
        ]
        .spacing(10)
        .into()
    }
}
