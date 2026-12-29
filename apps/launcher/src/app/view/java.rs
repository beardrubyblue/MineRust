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
        let path = &self.draft.java_path;
        let same = self.same_java();
        let other_major = self
            .draft
            .java_major
            .zip(self.required_java())
            .is_some_and(|(a, b)| a != b);
        let automatic = path.trim().is_empty() || other_major;
        let active = self.plan.as_ref().filter(|_| same);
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
            _ if !same && local.is_some() => {
                "Проверка запустит выбранную Java без запуска игры.".into()
            }
            _ if !same && automatic => "Сохраните настройки для автоматического выбора.".into(),
            _ if !same => "Сохраните выбор перед проверкой Java.".into(),
            _ if other_major => format!(
                "Выбор Java {} сохранён. Для этой игры действует автовыбор.",
                self.draft.java_major.unwrap_or_default()
            ),
            _ if verified => "Java проверена и готова к запуску.".into(),
            Some(Source::System(version)) => format!("Автовыбор · Системная Java {version} x64"),
            Some(Source::Managed { .. }) if present => {
                "Java от Mojang найдена в папке MineRust.".into()
            }
            Some(Source::Managed { other, .. }) if !other.is_empty() => format!(
                "Найдена Java {}. Подходящую версию установит MineRust.",
                other[0]
            ),
            Some(Source::Managed { .. }) => {
                "При запуске MineRust установит подходящую Java от Mojang.".into()
            }
            Some(Source::Manual) => "Используется выбранный java.exe.".into(),
            _ if self.loading => "Уточняем требования игры…".into(),
            _ => "Для проверки совместимости обновите каталог Mojang.".into(),
        };
        let title = row![
            accent(CUP, 19.),
            text(format!("Minecraft {}", self.prefs.version))
                .font(MED)
                .size(17),
            space::horizontal(),
            text(
                self.required_java()
                    .map(|major| format!("Требуется Java {major} x64"))
                    .unwrap_or_default()
            )
            .size(14)
            .color(MUTED)
            .font(MED)
        ]
        .spacing(10)
        .align_y(Center);
        let detected = self.active_java_path().filter(|_| present);
        let edit = text_input(
            detected
                .as_deref()
                .unwrap_or("Автоматически или укажите путь к java.exe"),
            path,
        )
        .style(input)
        .padding(10)
        .size(14)
        .on_input_maybe(self.job.is_none().then_some(Message::EditJava));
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
        let (caption, message) = if path.is_empty() {
            ("Повторить поиск", Message::RescanJava)
        } else {
            ("Выбирать автоматически", Message::EditJava(String::new()))
        };
        let help = row![
            text(note)
                .size(13)
                .width(Fill)
                .color(if verified { OK } else { MUTED }),
            button(
                row![
                    accent(RELOAD, 14.),
                    text(caption).size(13).font(MED).color(GOLD)
                ]
                .align_y(Center)
                .spacing(6)
            )
            .style(ghost)
            .padding(3)
            .on_press_maybe(
                (self.job.is_none() && (!path.is_empty() || self.runtimes.search.is_none()))
                    .then_some(message)
            )
        ]
        .spacing(6)
        .align_y(Center);
        container(column![title, row![edit, check].spacing(10).align_y(Center), help].spacing(8))
            .style(panel)
            .padding([12, 16])
            .into()
    }

    fn runtime_row(&self, runtime: &Runtime, active: Option<&str>) -> Ui<'_> {
        let path = runtime.path();
        let selected = if self.draft.java_path.is_empty() {
            active == Some(path.as_str())
        } else {
            path == self.draft.java_path
        };
        let compatible = runtime.compatible(self.required_java());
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
                text(source).size(13).color(MUTED)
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
            label("Не подходит").into()
        } else if selected {
            text(if self.draft.java_path.is_empty() {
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
        let (status, scan) = match &manager.search {
            Some(search) if manager.full => (
                format!("Проверено папок · {}", search.count()),
                small("Остановить", Some(Message::StopScan)),
            ),
            Some(_) => (
                "Ищем в системе и MineRust…".to_owned(),
                small("Поиск на ПК", None),
            ),
            None => (
                manager.status.unwrap_or("Система и MineRust").to_owned(),
                small(
                    "Поиск на ПК",
                    self.job.is_none().then_some(Message::ScanDisks),
                ),
            ),
        };
        let mut list = column![
            row![
                text(format!("Найдено · {count}")).font(MED).size(17),
                text(status).size(13).color(MUTED),
                space::horizontal(),
                scan
            ]
            .align_y(Center)
            .spacing(12)
        ]
        .spacing(12);
        let active = self.active_java_path();
        for runtime in &manager.rows {
            list = list
                .push(separator())
                .push(self.runtime_row(runtime, active.as_deref()));
        }
        let info = if manager.search.is_some() && manager.full {
            "Поиск идёт в фоне. Можно перейти на другую вкладку."
        } else {
            "Поиск на ПК проверяет локальные диски. Java из других лаунчеров можно выбрать только вручную."
        };
        list = list.push(text(info).size(13).color(MUTED));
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
        let official = row![
            column![
                text("Java от Mojang").size(16).font(MED),
                text("Только в папке MineRust").size(13).color(MUTED)
            ]
            .spacing(2)
            .width(Fill),
            actions,
        ]
        .spacing(8)
        .align_y(Center);
        column![
            self.java_choice(),
            container(list).style(panel).padding([10, 16]).width(Fill),
            container(official)
                .style(panel)
                .padding([9, 16])
                .width(Fill),
        ]
        .spacing(10)
        .into()
    }
}
