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

pub const BG: Color = color!(0x10141e);
pub const FG: Color = color!(0xf6f7fb);
const MUTED: Color = color!(0xadb9cf);
const PANEL: Color = color!(0x1b2230);
const LINE: Color = color!(0x2d3749);
const GOLD: Color = color!(0xffb56a);
const INK: Color = color!(0x28180c);
const OK: Color = color!(0x66dbb0);
const ERROR: Color = color!(0xff9d95);
const EDGE: f32 = 32.;

fn border(c: Color, r: f32) -> Border {
    Border {
        color: c,
        width: 1.,
        radius: r.into(),
    }
}
fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let accent = match status {
        text_input::Status::Focused { .. } => GOLD,
        text_input::Status::Hovered => MUTED,
        _ => LINE,
    };
    text_input::Style {
        background: PANEL.into(),
        border: border(accent, 9.),
        icon: MUTED,
        placeholder: MUTED,
        value: FG,
        selection: color!(0x4e5e78),
    }
}

fn control(_: &Theme, status: button::Status) -> button::Style {
    let (bg, line) = match status {
        button::Status::Hovered => (color!(0x232e40), color!(0x51617a)),
        button::Status::Pressed => (color!(0x161e2d), GOLD),
        button::Status::Disabled => (color!(0x151b26), LINE),
        _ => (PANEL, color!(0x344055)),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: if status == button::Status::Disabled {
            MUTED
        } else {
            FG
        },
        border: border(line, 10.),
        ..Default::default()
    }
}

fn primary(_: &Theme, status: button::Status) -> button::Style {
    let (top, bottom) = match status {
        button::Status::Hovered => (color!(0xffd798), color!(0xffb566)),
        button::Status::Pressed => (color!(0xf5984c), color!(0xffb870)),
        button::Status::Disabled => (color!(0x948572), color!(0x857263)),
        _ => (color!(0xffc880), color!(0xffa653)),
    };
    let fill = gradient::Linear::new(Degrees(180.))
        .add_stop(0., top)
        .add_stop(1., bottom);
    button::Style {
        background: Some(fill.into()),
        text_color: INK,
        border: Border::default().rounded(11),
        ..Default::default()
    }
}

fn ghost(_: &Theme, status: button::Status) -> button::Style {
    let (bg, fg) = match status {
        button::Status::Hovered => (PANEL, FG),
        button::Status::Pressed => (LINE, GOLD),
        button::Status::Disabled => (Color::TRANSPARENT, color!(0x78859c)),
        _ => (Color::TRANSPARENT, MUTED),
    };
    button::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: Border::default().rounded(8),
        ..Default::default()
    }
}

fn panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(color!(0x171e2b).into()),
        border: border(LINE, 14.),
        ..Default::default()
    }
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
    button(text(s).size(15).font(BOLD))
        .padding([11, 20])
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
    container(
        container(space().width(7).height(7)).style(move |_| container::Style {
            background: Some(color.into()),
            border: Border::default().rounded(5),
            ..Default::default()
        }),
    )
    .padding(3)
    .style(move |_| container::Style {
        background: Some(color.scale_alpha(0.13).into()),
        border: Border::default().rounded(7),
        ..Default::default()
    })
    .into()
}

impl App {
    fn tab(&self, page: Page, title: &'static str, symbol: &str, width: f32) -> Ui<'static> {
        let active = self.page == page && !self.journal_open;
        let glyph = if active {
            accent(symbol, 20.)
        } else {
            icon(symbol, 20.)
        };
        let face = row![glyph, text(title).size(15).font(MED)]
            .align_y(Center)
            .spacing(9);
        let tab = button(container(face).center(Fill))
            .width(width)
            .height(50)
            .style(move |theme, status| {
                let mut style = ghost(theme, status);
                if active {
                    style.text_color = GOLD;
                }
                style
            })
            .on_press_maybe((self.can_browse() && !active).then_some(Message::Go(page)));
        column![
            space().height(11),
            tab,
            space().height(8),
            container(space().height(3).width(width - 18.)).style(move |_| container::Style {
                background: active.then_some(GOLD.into()),
                border: Border::default().rounded(iced::border::top(2)),
                ..Default::default()
            })
        ]
        .align_x(Center)
        .into()
    }

    fn header(&self, compact: bool) -> Ui<'_> {
        let brand = row![icon(MARK, 33.), text("MineRust").font(BOLD).size(24)]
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
        let account = button(account.spacing(10).align_y(Center))
            .on_press_maybe(self.job.is_none().then_some(message))
            .padding([10, 16])
            .style(control);
        let folder = hint(
            button(icon(FOLDER, 21.))
                .padding(10)
                .style(ghost)
                .on_press(Message::Folder),
            "Папка MineRust",
        );
        let journal = hint(
            button(if self.journal_open || self.error.is_some() {
                accent(JOURNAL, 21.)
            } else {
                icon(JOURNAL, 21.)
            })
            .padding(9)
            .style(ghost)
            .on_press(Message::ToggleJournal),
            "Журнал событий",
        );
        container(
            row![
                brand,
                space().width(if compact { 10. } else { 18. }),
                divider(25.),
                space().width(9),
                self.tab(Page::Home, "Игра", PAD, if compact { 82. } else { 91. }),
                self.tab(
                    Page::Library,
                    "Версии",
                    LIBRARY,
                    if compact { 100. } else { 111. }
                ),
                self.tab(
                    Page::Settings,
                    "Настройки",
                    SETTINGS,
                    if compact { 128. } else { 138. }
                ),
                space::horizontal(),
                journal,
                folder,
                space().width(9),
                account
            ]
            .align_y(Center),
        )
        .padding(padding::horizontal(if compact { 20. } else { EDGE }))
        .into()
    }

    fn footer(&self) -> Ui<'_> {
        if let Some(Job::Download(target)) = self.job
            && let Some(info) = self.progress.transfer()
            && info.files > 0
        {
            return self.download_footer(target, info);
        }
        let mut progress = 0.;
        let (color, status) = match self.job {
            Some(Job::Restarting) => (GOLD, "Устанавливаем обновление MineRust…".into()),
            Some(Job::Login | Job::Restore) => {
                let (step, label) = self.login.step.status();
                progress = f32::from(step - 1) / 6.;
                (GOLD, format!("Вход   {step} / 6    ·    {label}…"))
            }
            Some(Job::Starting) => (GOLD, format!("Запуск Minecraft {}…", self.prefs.version)),
            Some(Job::Probe) => (GOLD, "Проверяем выбранную Java…".to_owned()),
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
            Some(Job::Removing) => (GOLD, "Удаляем файлы клиента…".into()),
            Some(job @ (Job::Inspect | Job::Download(_))) => {
                let (fraction, message) = install_status(job, self.progress.snapshot());
                progress = fraction;
                (GOLD, message)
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
                    (GOLD, "Журнал доступен только в этом окне".into())
                }
            }
            _ if self.error.is_some() => (ERROR, self.error.clone().unwrap_or_default()),
            _ if self.settings_warning.is_some() => {
                (GOLD, self.settings_warning.unwrap_or_default().into())
            }
            _ if self.loading => (GOLD, "Загружаем данные Mojang…".into()),
            _ if self.notice.is_some() => (OK, self.notice.clone().unwrap_or_default()),
            _ if self.catalog_warning.is_some()
                && matches!(self.page, Page::Home | Page::Library) =>
            {
                (GOLD, self.catalog_warning.clone().unwrap_or_default())
            }
            _ if self.page == Page::Library => {
                (OK, "Здесь показаны только установки MineRust".into())
            }
            _ if self.page == Page::Settings && self.draft != self.prefs => {
                (GOLD, "Есть несохранённые изменения".into())
            }
            _ if self.page == Page::Settings => (MUTED, match self.section {
                Section::Java => "Выбирайте Java из доверенных источников. Поиск не запускает найденные программы.",
                Section::Memory => "Лимит памяти можно изменить перед следующим запуском игры.",
                Section::Window => "Настройки окна применяются после сохранения.",
            }.into()),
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
                bar: GOLD.into(),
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
                .size(14)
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
                .padding(Padding::new(0.).left(EDGE).right(EDGE - 9.).vertical(10))
                .center_y(if flexible {
                    iced::Shrink
                } else {
                    iced::Length::Fixed(54.)
                })
        ]
        .into()
    }

    pub(super) fn view(&self) -> Ui<'_> {
        column![
            responsive(|size| self.header(size.width < 930.)).height(72),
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
