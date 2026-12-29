use super::*;
use crate::app::readiness::{Java, Report};
use iced::widget::column;

fn item(
    title: &'static str,
    detail: String,
    color: Color,
    action: Option<(&'static str, Message)>,
) -> Ui<'static> {
    let mut line = row![
        dot(color),
        text(title).font(MED).size(14).width(122),
        text(detail).size(14).color(MUTED).width(Fill)
    ]
    .spacing(12)
    .align_y(Center);
    if let Some((caption, message)) = action {
        line = line.push(
            button(
                row![text(caption).size(13).font(MED), icon(NEXT, 14.)]
                    .spacing(5)
                    .align_y(Center),
            )
            .style(ghost)
            .padding([5, 6])
            .on_press(message),
        );
    }
    container(line)
        .padding(padding::left(16).right(10).vertical(3))
        .width(Fill)
        .align_y(Center)
        .height(39)
        .into()
}

impl App {
    pub(super) fn readiness_view(&self, report: &Report) -> Ui<'_> {
        let files = report.files;
        let fits = files.check_space().is_ok();
        let installed = files.missing == 0;
        let java = match &report.java {
            Java::Compatible(name) => (name.clone(), OK),
            Java::Incompatible(name) => {
                (format!("{name} · нужна Java {} x64", report.major), ERROR)
            }
            Java::Install => (
                format!("Java {} x64 установится вместе с игрой", report.major),
                WARN,
            ),
            Java::Missing => (
                "Файл java.exe не найден. Выберите другую среду".into(),
                ERROR,
            ),
            Java::Unknown => ("Версия не определена. Проверьте Java вручную".into(), WARN),
        };
        let limit = self.memory.limit(&self.prefs);
        let memory = match self.memory.warning(&self.prefs) {
            _ if self.memory.total == 0 => (
                format!("Лимит {limit} ГБ · свободная память неизвестна"),
                WARN,
            ),
            Some(_) => (
                format!("Лимит {limit} ГБ · рекомендуем освободить память или снизить лимит"),
                WARN,
            ),
            None => (
                format!(
                    "Лимит {limit} ГБ · свободно {}",
                    format_size(self.memory.available)
                ),
                OK,
            ),
        };
        let (account, account_color) = match &self.account {
            Some(a) if a.needs_refresh() => ("Перед запуском нужно обновить сессию", WARN),
            Some(_) => ("Вход выполнен", OK),
            None => ("Для установки и игры войдите в Microsoft", WARN),
        };
        let title = row![
            text("Готовность к запуску").size(21).font(BOLD),
            space::horizontal(),
            button(
                row![icon(BACK, 16.), text("К списку версий").size(14).font(MED)]
                    .align_y(Center)
                    .spacing(8)
            )
            .style(ghost)
            .padding([7, 9])
            .on_press(Message::Go(Page::Library))
        ]
        .align_y(Center);
        let list = column![
            item(
                "Файлы игры",
                if installed {
                    format!("Все файлы проверены · {}", files.cached)
                } else {
                    format!(
                        "В кэше {}/{} · скачать {}",
                        files.cached,
                        files.cached + files.missing,
                        format_size(files.bytes)
                    )
                },
                if installed { OK } else { WARN },
                None
            ),
            separator(),
            item(
                "Место на диске",
                format!(
                    "Нужно {} · свободно {}",
                    format_size(files.disk_bytes),
                    format_size(files.available)
                ),
                if fits { OK } else { ERROR },
                None
            ),
            separator(),
            item(
                "Среда Java",
                java.0,
                java.1,
                Some(("Менеджер Java", Message::Section(Section::Java)))
            ),
            separator(),
            item(
                "ОЗУ",
                memory.0,
                memory.1,
                Some(("Память", Message::Go(Page::Settings)))
            ),
            separator(),
            item(
                "Каталог Mojang",
                if report.online {
                    "Доступен".into()
                } else {
                    "Нет ответа. Проверьте подключение".into()
                },
                if report.online { OK } else { WARN },
                (!report.online).then_some(("Повторить", Message::Reload))
            ),
            separator(),
            item(
                "Профиль",
                account.into(),
                account_color,
                Some(("Аккаунт", Message::Go(Page::Account)))
            )
        ];
        let body = column![title, container(list).style(panel).width(Fill)]
            .spacing(12)
            .padding(padding::horizontal(EDGE).top(15).bottom(18));
        scrollable(body).height(Fill).into()
    }
}
