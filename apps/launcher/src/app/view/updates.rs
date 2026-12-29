use super::*;
use crate::app::updater::{Action, State};
use crate::updates::{CURRENT, SUPPORTED};
use iced::widget::column;

fn control_button(label: &'static str, action: Action, bright: bool, enabled: bool) -> Ui<'static> {
    button(text(label).size(14).font(BOLD))
        .padding([8, 14])
        .style(if bright { primary } else { control })
        .on_press_maybe(enabled.then_some(Message::Update(action)))
        .into()
}

impl App {
    // Background errors stay in Settings. Only an actionable update or a
    // user-initiated transfer needs space on top of the home artwork.
    pub(super) fn update_banner(&self) -> Option<Ui<'_>> {
        if matches!(
            self.updater.state,
            State::Idle | State::Checking | State::Current | State::NoRelease | State::Unreachable
        ) {
            return None;
        }
        let card = container(self.update_controls())
            .padding(padding::left(15).right(7).vertical(7))
            .style(|_| container::Style {
                background: Some(color!(0x101622).scale_alpha(0.96).into()),
                border: border(color!(0x485062), 13.),
                ..Default::default()
            });
        Some(
            container(card)
                .align_right(Fill)
                .padding(padding::right(EDGE).top(18))
                .into(),
        )
    }

    pub(super) fn update_controls(&self) -> Ui<'_> {
        let version = |version: String| text(format!("MineRust {version}")).size(15).font(MED);
        let current = version(CURRENT.to_owned());
        if !SUPPORTED && !cfg!(test) {
            return current.color(MUTED).into();
        }
        let row = row![].align_y(Center).spacing(13);
        match &self.updater.state {
            State::Available(update) => row
                .push(accent(RELOAD, 18.))
                .push(version(update.version.to_string()))
                .push(control_button("Обновить", Action::Download, true, true))
                .into(),
            State::Downloading(update, monitor) => {
                let Some(info) = monitor.transfer() else {
                    return current.into();
                };
                let fraction = info.fraction();
                let progress = progress_bar(0.0..=1., fraction)
                    .girth(5)
                    .length(175)
                    .style(|_| progress_bar::Style {
                        background: LINE.into(),
                        bar: GOLD.into(),
                        border: Border::default().rounded(4.),
                    });
                let percent = (fraction * 100.) as u32;
                let caption = if info.paused {
                    format!("Пауза   {percent}%")
                } else if info.received >= info.bytes {
                    "Проверка SHA-256".into()
                } else if let (Some(rate), Some(eta)) = (info.speed, info.eta()) {
                    format!(
                        "{percent}% · {}/с · ≈ {}",
                        format_size(rate),
                        transfer::time_left(eta)
                    )
                } else {
                    format!("Загрузка   {percent}%")
                };
                let pause = hint(
                    button(icon(if info.paused { RESUME } else { PAUSE }, 17.))
                        .padding(8)
                        .style(ghost)
                        .on_press_maybe((info.paused || info.received < info.bytes).then_some(
                            Message::Update(Action::Pause(self.updater.generation, !info.paused)),
                        )),
                    if info.paused {
                        "Продолжить загрузку"
                    } else {
                        "Приостановить загрузку"
                    },
                );
                let cancel = hint(
                    button(icon(CLOSE, 17.))
                        .padding(8)
                        .on_press(Message::Update(Action::Cancel))
                        .style(ghost),
                    "Отменить обновление",
                );
                row.push(version(update.version.to_string()))
                    .push(column![text(caption).size(13).font(MED), progress].spacing(5))
                    .push(pause)
                    .push(cancel)
                    .into()
            }
            State::Ready(update) => {
                let enabled = self.can_restart();
                let action = control_button("Перезапустить", Action::Restart, true, enabled);
                let label = if enabled {
                    format!("MineRust {} готов", update.version)
                } else if matches!(self.job, Some(Job::Game | Job::Starting)) {
                    "Сначала закройте игру".into()
                } else if self.job.is_some() {
                    "Дождитесь завершения операции".into()
                } else {
                    "Сохраните изменения".into()
                };
                row.push(dot(OK))
                    .push(text(label).font(MED).size(15))
                    .push(action)
                    .into()
            }
            State::Failed(_) => row
                .push(dot(ERROR))
                .push(text("Ошибка загрузки MineRust").size(14))
                .push(control_button(
                    "Повторить загрузку",
                    Action::Download,
                    false,
                    true,
                ))
                .into(),
            State::RestartFailed => row
                .push(dot(ERROR))
                .push(text("Не удалось обновить MineRust").size(14))
                .push(control_button(
                    "Проверить снова",
                    Action::Check,
                    false,
                    true,
                ))
                .into(),
            State::Restarting => row
                .push(dot(GOLD))
                .push(text("Перезапускаем MineRust…").size(15))
                .into(),
            State::Checking => row
                .push(current)
                .push(text("Проверяем обновления…").size(14).color(MUTED))
                .into(),
            state => {
                let status = match state {
                    State::Current => "Последняя версия",
                    State::NoRelease => "Релизов пока нет",
                    State::Unreachable => "Проверка недоступна",
                    _ => "",
                };
                row.push(current)
                    .push(text(status).color(MUTED).size(14))
                    .push(control_button(
                        "Проверить обновления",
                        Action::Check,
                        false,
                        true,
                    ))
                    .into()
            }
        }
    }
}
