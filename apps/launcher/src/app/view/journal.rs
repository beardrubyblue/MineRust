use super::*;
use crate::journal::Level;
use iced::widget::column;

impl App {
    pub(super) fn journal_view(&self) -> Ui<'_> {
        let back = hint(
            button(icon(BACK, 19.))
                .padding(10)
                .style(control)
                .on_press(Message::ToggleJournal),
            "Назад (Esc)",
        );
        let copy = button(
            row![icon(COPY, 17.), text("Копировать").size(14).font(MED)]
                .spacing(8)
                .align_y(Center),
        )
        .padding([10, 14])
        .style(control)
        .on_press_maybe((!self.journal.rows.is_empty()).then_some(Message::CopyJournal));
        let file = button(
            row![icon(EXTERNAL, 17.), text("Открыть файл").size(14).font(MED)]
                .spacing(8)
                .align_y(Center),
        )
        .padding([10, 14])
        .style(control)
        .on_press_maybe(self.journal.file_ready.then_some(Message::OpenJournal));
        let title = row![
            back,
            text("Журнал событий").size(26).font(BOLD),
            space::horizontal(),
            copy,
            file
        ]
        .align_y(Center)
        .spacing(12);
        let note = self.journal_note.unwrap_or(if self.journal.file_ready {
            "«Копировать» добавит к событиям сведения о Java, памяти и диске без личных путей и данных аккаунта."
        } else {
            "Файл журнала недоступен. События этого сеанса можно скопировать из окна."
        });
        let rows = self.journal.rows.iter().rev().map(|event| {
            let color = match event.level {
                Level::Info => MUTED,
                Level::Success => OK,
                Level::Error => ERROR,
            };
            let line = row![
                text(event.time.format("%H:%M:%S").to_string())
                    .font(Font::MONOSPACE)
                    .size(14)
                    .color(MUTED)
                    .width(78),
                row![
                    dot(color),
                    text(event.level.label()).font(MED).size(14).color(color)
                ]
                .spacing(7)
                .align_y(Center)
                .width(92),
                text(&event.message)
                    .size(15)
                    .width(Fill)
                    .color(if event.level == Level::Error {
                        ERROR
                    } else {
                        FG
                    }),
            ]
            .spacing(12)
            .align_y(Center);
            column![
                container(line)
                    .padding([13, 18])
                    .width(Fill)
                    .style(move |_| {
                        container::background(if event.level == Level::Error {
                            color!(0x29191c)
                        } else {
                            PANEL
                        })
                    }),
                separator()
            ]
            .into()
        });
        let list = scrollable(column(rows)).width(Fill).height(Fill);
        let body = column![
            title,
            text(note).size(14).color(MUTED),
            container(list).style(panel).padding(2).clip(true)
        ]
        .spacing(16);
        column![
            separator(),
            container(body)
                .height(Fill)
                .padding(padding::horizontal(EDGE).vertical(21))
        ]
        .height(Fill)
        .into()
    }
}
