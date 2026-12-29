mod home;
mod icons;
mod java;
mod journal;
mod library;
mod settings;
mod transfer;
mod updates;

use super::{App, Job, Message, OptionKey, Page, Section, Target, versions};
use crate::download::{Stage, format_size};
use iced::widget::{
    button, column, container, image, mouse_area, opaque, progress_bar, responsive, row,
    scrollable, slider, space, stack, svg, text, text_input, tooltip,
};
use iced::{
    Border, Center, Color, ContentFit, Degrees, Element, Fill, Font, Padding, Theme, color, font,
    gradient, padding, window,
};
pub(super) use icons::window_icon;
use icons::*;

type Ui<'a> = Element<'a, Message>;
pub const FONT: Font = Font::with_name("Segoe UI");
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..FONT
};
const MED: Font = Font {
    weight: font::Weight::Semibold,
    ..FONT
};

// Shared neutral surfaces, foregrounds and states for every launcher screen.
pub const BG: Color = color!(0x09090b);
pub const FG: Color = color!(0xfafafa);
const MUTED: Color = color!(0xa1a1aa);
const PANEL: Color = color!(0x121214);
const SUBTLE: Color = color!(0x1c1c20);
const LINE: Color = color!(0x2b2b30);
const HOVER: Color = color!(0x27272a);
const ACCENT: Color = color!(0xf4f4f5);
const INK: Color = color!(0x18181b);
const OK: Color = color!(0x51d5a1);
const WARN: Color = color!(0xfbbf68);
const ERROR: Color = color!(0xfb8e94);
const EDGE: f32 = 28.;

fn border(c: Color, r: f32) -> Border {
    Border {
        color: c,
        width: 1.,
        radius: r.into(),
    }
}

fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let edge = match status {
        text_input::Status::Focused { .. } => MUTED,
        text_input::Status::Hovered => color!(0x52525b),
        _ => LINE,
    };
    text_input::Style {
        background: BG.into(),
        border: border(edge, 7.),
        icon: MUTED,
        placeholder: MUTED,
        value: FG,
        selection: color!(0x52525b),
    }
}

fn control(_: &Theme, status: button::Status) -> button::Style {
    let (bg, line) = match status {
        button::Status::Hovered => (HOVER, color!(0x45454a)),
        button::Status::Pressed => (SUBTLE, MUTED),
        button::Status::Disabled => (PANEL, LINE),
        _ => (color!(0x19191c), color!(0x34343a)),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: if status == button::Status::Disabled {
            MUTED
        } else {
            FG
        },
        border: border(line, 7.),
        ..Default::default()
    }
}

fn primary(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => color!(0xe4e4e7),
        button::Status::Pressed => color!(0xd4d4d8),
        button::Status::Disabled => color!(0x71717a),
        _ => ACCENT,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: INK,
        border: Border::default().rounded(7),
        ..Default::default()
    }
}

fn ghost(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (HOVER, FG),
        button::Status::Pressed => (SUBTLE, FG),
        button::Status::Disabled => (Color::TRANSPARENT, color!(0x71717a)),
        _ => (Color::TRANSPARENT, MUTED),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: Border::default().rounded(6),
        ..Default::default()
    }
}

fn panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(PANEL.into()),
        border: border(LINE, 11.),
        ..Default::default()
    }
}

fn badge(value: impl Into<String>) -> Ui<'static> {
    container(
        text(value.into())
            .size(12)
            .font(MED)
            .color(color!(0xd4d4d8)),
    )
    .padding([3, 8])
    .style(|_| container::Style {
        background: Some(HOVER.into()),
        border: Border::default().rounded(6),
        ..Default::default()
    })
    .into()
}
fn separator() -> Ui<'static> {
    container(space().height(1).width(Fill))
        .style(|_| container::background(LINE))
        .into()
}

fn divider(height: f32) -> Ui<'static> {
    container(space().height(height).width(1))
        .style(|_| container::background(LINE))
        .into()
}

fn label(s: &str) -> iced::widget::Text<'_> {
    text(s).size(13).font(MED).color(MUTED)
}

fn action<'a>(s: &'a str, msg: Message, bright: bool) -> Ui<'a> {
    button(text(s).size(14).font(MED))
        .padding([9, 16])
        .style(if bright { primary } else { control })
        .on_press(msg)
        .into()
}

fn hint<'a>(content: impl Into<Ui<'a>>, caption: &'a str) -> Ui<'a> {
    tooltip(content, text(caption).size(14), tooltip::Position::Bottom)
        .style(|_| container::Style {
            background: Some(LINE.into()),
            text_color: Some(FG),
            border: Border::default().rounded(6),
            ..Default::default()
        })
        .gap(6)
        .padding(8)
        .into()
}

fn dot(color: Color) -> Ui<'static> {
    container(space().width(7).height(7))
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border::default().rounded(4),
            ..Default::default()
        })
        .into()
}

impl App {
    fn tab(&self, page: Page, title: &'static str) -> Ui<'static> {
        let active = self.page == page && !self.journal_open;
        button(text(title).size(14).font(MED))
            .padding([8, 14])
            .style(move |theme, status| {
                let mut style = ghost(theme, status);
                if active {
                    style.background = Some(HOVER.into());
                    style.text_color = FG;
                }
                style
            })
            .on_press_maybe((self.can_browse() && !active).then_some(Message::Go(page)))
            .into()
    }
    fn header(&self, compact: bool) -> Ui<'_> {
        let brand = row![icon(MARK, 26.), text("MineRust").font(BOLD).size(21)]
            .align_y(Center)
            .spacing(10);
        let (account, message) = if let Some(a) = &self.account {
            (
                row![dot(OK), text(&a.name).size(15).font(MED)],
                Message::Go(Page::Account),
            )
        } else {
            (
                row![
                    icon(MS, 17.),
                    text(if compact {
                        "Войти"
                    } else {
                        "Войти в Microsoft"
                    })
                    .size(15)
                    .font(MED)
                ],
                Message::Login,
            )
        };
        let account = button(account.spacing(8).align_y(Center))
            .on_press_maybe(self.job.is_none().then_some(message))
            .padding([8, 14])
            .style(control);
        let folder = hint(
            button(icon(FOLDER, 18.))
                .padding(10)
                .style(ghost)
                .on_press(Message::Folder),
            "Папка MineRust",
        );
        let journal = hint(
            button(if self.journal_open || self.error.is_some() {
                accent(JOURNAL, 18.)
            } else {
                icon(JOURNAL, 18.)
            })
            .padding(9)
            .style(ghost)
            .on_press(Message::ToggleJournal),
            "Журнал событий",
        );
        container(
            row![
                brand,
                space().width(if compact { 18. } else { 28. }),
                self.tab(Page::Home, "Игра"),
                self.tab(Page::Library, "Версии"),
                self.tab(Page::Settings, "Настройки"),
                space::horizontal(),
                journal,
                folder,
                space().width(9),
                account
            ]
            .align_y(Center),
        )
        .padding(padding::horizontal(if compact { 20. } else { EDGE }))
        .center_y(Fill)
        .into()
    }

    fn footer(&self) -> Ui<'_> {
        // Avoid a permanent second footer below forms and secondary screens.
        if self.page != Page::Home
            && !self.journal_open
            && self.job.is_none()
            && self.error.is_none()
            && self.settings_warning.is_none()
            && self.notice.is_none()
            && self.catalog_warning.is_none()
            && !self.loading
        {
            return space().height(0).into();
        }
        if let Some(Job::Download(target)) = self.job
            && let Some(info) = self.progress.transfer()
            && info.files > 0
        {
            return self.download_footer(target, info);
        }
        let mut progress = 0.;
        let (color, status) = match self.job {
            Some(Job::Restarting) => (WARN, "Устанавливаем обновление MineRust…".into()),
            Some(Job::Login | Job::Restore) => {
                let (step, label) = self.login.step.status();
                progress = f32::from(step - 1) / 6.;
                (WARN, format!("Вход   {step} / 6    ·    {label}…"))
            }
            Some(Job::Starting) => (WARN, format!("Запуск Minecraft {}…", self.prefs.version)),
            Some(Job::Probe) => (WARN, "Проверяем выбранную Java…".to_owned()),
            Some(Job::Game) => {
                let action = if self.prefs.close_to_tray && cfg!(windows) {
                    "скроет лаунчер в трей"
                } else {
                    "свернёт лаунчер"
                };
                (
                    OK,
                    format!(
                        "Minecraft {} запущен  ·  Кнопка × {action}",
                        self.prefs.version
                    ),
                )
            }
            Some(Job::Removing) => (WARN, "Удаляем файлы клиента…".into()),
            Some(job @ (Job::Inspect | Job::Download(_))) => {
                let (fraction, message) = install_status(job, self.progress.snapshot());
                progress = fraction;
                (WARN, message)
            }
            _ if self.journal_open => {
                if self.journal.file_ready {
                    (
                        OK,
                        format!(
                            r"Событий в окне  ·  {}     Файл  ·  logs\launcher.log",
                            self.journal.rows.len()
                        ),
                    )
                } else {
                    (WARN, "Журнал доступен только в этом окне".into())
                }
            }
            _ if self.error.is_some() => (ERROR, self.error.clone().unwrap_or_default()),
            _ if self.settings_warning.is_some() => {
                (WARN, self.settings_warning.unwrap_or_default().into())
            }
            _ if self.loading => (WARN, "Загружаем данные Mojang…".into()),
            _ if self.notice.is_some() => (OK, self.notice.clone().unwrap_or_default()),
            _ if self.catalog_warning.is_some()
                && matches!(self.page, Page::Home | Page::Library) =>
            {
                (WARN, self.catalog_warning.clone().unwrap_or_default())
            }
            _ if self.page == Page::Library => {
                (OK, "Здесь показаны только установки MineRust".into())
            }
            _ if self.plan.is_some() => {
                let size = self.plan.as_ref().map_or(0, |p| p.size());
                (
                    OK,
                    format!(
                        "Каталог Mojang   ·   {}   ·   Всего {}",
                        version_count(self.releases.len()),
                        format_size(size)
                    ),
                )
            }
            _ => (MUTED, "Обновите каталог версий".into()),
        };
        let bar = progress_bar(0.0..=1., progress)
            .length(Fill)
            .girth(if progress > 0. { 3 } else { 1 })
            .style(|_| progress_bar::Style {
                background: LINE.into(),
                bar: ACCENT.into(),
                border: Border::default(),
            });
        let right: Ui = if self.abort.is_some() && (self.page != Page::Home || self.journal_open) {
            action("Отменить", Message::Cancel, false)
        } else if self.error.is_some() && self.job.is_none() && !self.journal_open {
            let mut buttons = row![].spacing(8).align_y(Center);
            if self.login.failed {
                buttons = buttons.push(action("Войти заново", Message::Login, false));
            } else if (self.plan.is_none() || self.catalog_warning.is_some())
                && !self.loading
                && (self.page == Page::Home || (self.page == Page::Library && self.plan.is_some()))
            {
                buttons = buttons.push(action("Повторить", Message::Reload, false));
            } else if self.page != Page::Settings
                && self.launch_error.is_some_and(|e| e.check_settings())
            {
                let open = if self.launch_error.is_some_and(|e| e.check_runtime()) {
                    Message::Section(Section::Java)
                } else {
                    Message::Go(Page::Settings)
                };
                buttons = buttons.push(action("К настройкам", open, false));
            } else if self.plan.is_some()
                && self.launch_error.is_some_and(|e| e.check_files())
                && matches!(self.page, Page::Home | Page::Library)
            {
                buttons = buttons.push(action("Проверить файлы", Message::Inspect, false));
            }
            buttons
                .push(action("Журнал", Message::ToggleJournal, false))
                .into()
        } else if self.settings_warning.is_some()
            && self.job.is_none()
            && !self.journal_open
            && matches!(self.page, Page::Home | Page::Library)
        {
            action("К настройкам", Message::Go(Page::Settings), false)
        } else if self.catalog_warning.is_some()
            && self.job.is_none()
            && !self.loading
            && !self.journal_open
            && (self.page == Page::Home || (self.page == Page::Library && self.plan.is_some()))
        {
            action("Повторить", Message::Reload, false)
        } else if self.page == Page::Home && self.job.is_none() && !self.journal_open {
            let item = |ico: &str, title: &'static str, msg| {
                button(
                    row![icon(ico, 17.), text(title).size(14).font(MED)]
                        .spacing(8)
                        .align_y(Center),
                )
                .padding([7, 9])
                .style(ghost)
                .on_press_maybe(msg)
            };
            let retry = self.plan.is_none() && !self.loading;
            let check = item(
                SHIELD,
                "Проверить файлы",
                self.plan.as_ref().map(|_| Message::Inspect),
            );
            let refresh = item(
                RELOAD,
                if retry {
                    "Повторить"
                } else {
                    "Обновить список"
                },
                (!self.loading).then_some(Message::Reload),
            );
            if retry {
                refresh.into()
            } else {
                row![check, divider(16.), refresh]
                    .spacing(8)
                    .align_y(Center)
                    .into()
            }
        } else {
            space().into()
        };
        let status =
            text(status)
                .width(Fill)
                .size(13)
                .color(if color == ERROR { ERROR } else { MUTED });
        let flexible = color == ERROR
            || (self.job.is_none()
                && (self.settings_warning.is_some() || self.catalog_warning.is_some()));
        let body: Ui = if flexible {
            container(scrollable(status.wrapping(text::Wrapping::WordOrGlyph)).height(iced::Shrink))
                .width(Fill)
                .max_height(70)
                .into()
        } else {
            status.into()
        };
        column![
            bar,
            container(row![dot(color), body, right].spacing(10).align_y(Center))
                .padding(Padding::new(0.).left(EDGE).right(EDGE - 9.).vertical(6))
                .center_y(if flexible {
                    iced::Shrink
                } else {
                    iced::Length::Fixed(46.)
                })
        ]
        .into()
    }

    pub(super) fn view(&self) -> Ui<'_> {
        column![
            responsive(|size| self.header(size.width < 930.)).height(62),
            if self.journal_open {
                self.journal_view()
            } else {
                match self.page {
                    Page::Home => self.home(),
                    Page::Library => self.library_view(),
                    Page::Settings => self.settings(),
                    Page::Account => self.account(),
                    Page::Registration => self.registration(),
                }
            },
            self.footer()
        ]
        .into()
    }
}

pub(super) fn install_status(job: Job, stage: Stage) -> (f32, String) {
    let subject = if job == Job::Download(Target::Java) {
        "Java"
    } else {
        "игры"
    };
    match stage {
        Stage::Preparing => (0., "Подготовка…".into()),
        Stage::ValidatingJava => (0., "Проверка версии и разрядности Java…".into()),
        Stage::Checking { checked, total } => (
            checked as f32 / total.max(1) as f32,
            format!("Проверка файлов {subject}  ·  {checked} из {total}"),
        ),
        Stage::Downloading {
            received,
            bytes,
            finished,
            files,
        } => {
            let fraction = if bytes > 0 {
                received as f32 / bytes as f32
            } else {
                finished as f32 / files.max(1) as f32
            };
            let fraction = if finished < files {
                fraction.min(0.99)
            } else {
                1.0
            };
            (
                fraction,
                format!(
                    "Загрузка {subject}  ·  {}%  ·  {} из {}  ·  Файлы {finished}/{files}",
                    (fraction * 100.) as u32,
                    format_size(received),
                    format_size(bytes)
                ),
            )
        }
        Stage::Ready if job == Job::Download(Target::Java) => {
            (1., "Проверка установленной Java…".into())
        }
        Stage::Ready if job == Job::Download(Target::Install) => {
            (1., "Завершение установки…".into())
        }
        Stage::Ready => (1., "Файлы готовы к запуску".into()),
    }
}

fn version_count(n: usize) -> String {
    let word = match (n % 100, n % 10) {
        (11..=14, _) => "версий",
        (_, 1) => "версия",
        (_, 2..=4) => "версии",
        _ => "версий",
    };
    format!("{n} {word}")
}
