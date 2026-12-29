use super::*;
use crate::download::Transfer;
use iced::widget::column;

pub(super) fn speed(info: Transfer) -> Option<(String, String)> {
    Some((
        format!("{}/с", format_size(info.speed?)),
        time_left(info.eta()?),
    ))
}

pub(super) fn time_left(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} с"),
        60..3600 => format!("{} мин {:02} с", seconds / 60, seconds % 60),
        _ => format!("{} ч {:02} мин", seconds / 3600, seconds % 3600 / 60),
    }
}

impl App {
    pub(super) fn download_footer(&self, target: Target, info: Transfer) -> Ui<'_> {
        let subject = if target == Target::Java {
            self.runtimes
                .installing
                .or_else(|| self.required_java())
                .map_or_else(|| "Java".into(), |major| format!("Java {major}"))
        } else {
            format!("Minecraft {}", self.prefs.version)
        };
        let fraction = info.fraction();
        let percent = format!("{}%", (fraction * 100.) as u32);
        let details = format!(
            "{} из {}    ·    Файлы {} / {}",
            format_size(info.received),
            format_size(info.bytes),
            info.finished,
            info.files
        );
        let label = if info.paused {
            "Пауза"
        } else if self.progress.retrying() {
            "Повторяем загрузку…"
        } else if info.received >= info.bytes {
            "Проверка файлов…"
        } else {
            "Загрузка"
        };
        let title = row![
            dot(if info.paused { MUTED } else { ACCENT }),
            text(subject).size(16).font(MED),
            text(percent).size(16).font(MED).color(ACCENT),
            text(label).size(14).color(MUTED)
        ]
        .spacing(10)
        .align_y(Center);
        let summary = column![title, text(details).size(13).color(MUTED)]
            .spacing(3)
            .width(Fill);
        let mut controls = row![summary].align_y(Center).spacing(14);
        if self.progress.retrying() && !info.paused {
            controls = controls.push(action(
                "Повторить сейчас",
                Message::RetryDownload(self.job_id),
                false,
            ));
        } else if !info.paused && info.received < info.bytes {
            let speed = if let Some((rate, eta)) = speed(info) {
                column![
                    text(rate).size(15).font(MED),
                    text(format!("Осталось ≈ {eta}")).size(13).color(MUTED)
                ]
                .spacing(3)
            } else {
                column![text("Расчёт скорости…").size(14).color(MUTED)]
            };
            controls = controls.push(speed.width(157));
        }
        if info.paused || info.received < info.bytes {
            let (glyph, caption) = if info.paused {
                (RESUME, "Продолжить")
            } else {
                (PAUSE, "Пауза")
            };
            controls = controls.push(
                button(
                    row![icon(glyph, 16.), text(caption).size(15).font(MED)]
                        .align_y(Center)
                        .spacing(8),
                )
                .style(control)
                .padding([10, 16])
                .on_press(Message::Pause(self.job_id, !info.paused)),
            );
        }
        if self.abort.is_some() && (self.page != Page::Home || self.journal_open) {
            controls = controls.push(action("Отменить", Message::Cancel, false));
        }
        let bar = progress_line(fraction, if info.paused { MUTED } else { ACCENT }, 0.).girth(4);
        column![
            bar,
            container(controls)
                .padding(padding::horizontal(EDGE))
                .center_y(64)
        ]
        .into()
    }
}
