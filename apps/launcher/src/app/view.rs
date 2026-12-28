use super::{App, Job, Message, Page};
use crate::download::{Stage, format_size};
use iced::widget::{
    button, column, container, image, overlay, pick_list, progress_bar, row, scrollable, slider,
    space, stack, svg, text, text_input, tooltip,
};
use iced::{
    Border, Center, Color, ContentFit, Element, Fill, Font, Padding, Pixels, Theme, color, font,
    window,
};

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
pub const FG: Color = color!(0xf5f6fa);
const MUTED: Color = color!(0xa2adbf);
const PANEL: Color = color!(0x1d2432);
const LINE: Color = color!(0x303949);
const GOLD: Color = color!(0xffb769);
const INK: Color = color!(0x251a14);
const MARK: &str = r##"<path fill="#ffce88" d="M12 0 23 6 12 12 1 6Z"/><path fill="#ff9752" d="M1 7 11.5 13v11L1 18Z"/><path fill="#e46139" d="M12.5 13 23 7v11l-10.5 6Z"/><path fill="#10141e" d="m4 10 5 2.8v5L7 16.7v-2l-1-.55v2L4 15Z"/>"##;
const FOLDER: &str = r#"<path d="M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/><path d="M3 10h18"/>"#;
const SETTINGS: &str = r#"<path d="M4 7h3m5 0h8M4 17h8m5 0h3"/><circle cx="9.5" cy="7" r="2.5"/><circle cx="14.5" cy="17" r="2.5"/>"#;
const MS: &str = r##"<path fill="#f35325" d="M1 1h10v10H1Z"/><path fill="#81bc06" d="M13 1h10v10H13Z"/><path fill="#05a6f0" d="M1 13h10v10H1Z"/><path fill="#ffba08" d="M13 13h10v10H13Z"/>"##;
const PLAY: &str = r##"<path d="M5 4Q5 1 8 3L21 11Q23 12 21 13L8 21Q5 23 5 20Z" fill="#251a14"/>"##;
const RELOAD: &str = r#"<path d="M20 5v6h-6m6 0a8 8 0 1 0-1.6 6"/>"#;
const BACK: &str = r#"<path d="m11 5-7 7 7 7M4 12h16"/>"#;
const MEMORY: &str = r#"<rect x="5" y="5" width="14" height="14" rx="3"/><path d="M9 2v3m6-3v3m-6 14v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"/><rect x="9" y="9" width="6" height="6" rx="1"/>"#;
const CUP: &str = r#"<path d="M4 10h13v4a6 6 0 0 1-6 6h-1a6 6 0 0 1-6-6Zm13 0h2a3 3 0 0 1 0 6h-2M7 6V3m4 3V3m4 3V3"/>"#;

fn icon(body: &str, size: f32) -> Ui<'static> {
    let stroke = if matches!(body, MARK | MS | PLAY) {
        "none"
    } else {
        "#c1cbd9"
    };
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="{stroke}" stroke-linejoin="round" stroke-linecap="round" stroke-width="1.75">{body}</svg>"#
    );
    svg(svg::Handle::from_memory(xml.into_bytes()))
        .width(size)
        .height(size)
        .into()
}

pub fn window_icon() -> Option<window::Icon> {
    let mut px = vec![0u8; 32 * 32 * 4];
    for y in 0i32..32 {
        for x in 0i32..32 {
            let d = (x - 16).abs();
            if d > 14 || y < d / 2 + 1 || y > 31 - d / 2 {
                continue;
            }
            let i = ((y * 32 + x) * 4) as usize;
            let col = if y < 16 - d / 2 {
                [255, 206, 136, 255]
            } else if x < 16 {
                [255, 151, 82, 255]
            } else {
                [228, 97, 57, 255]
            };
            px[i..i + 4].copy_from_slice(&col);
        }
    }
    window::icon::from_rgba(px, 32, 32).ok()
}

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
    let bg = match status {
        button::Status::Hovered => LINE,
        button::Status::Pressed => color!(0x384554),
        _ => PANEL,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: FG,
        border: border(LINE, 9.),
        ..Default::default()
    }
}
fn primary(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => color!(0xffc88c),
        button::Status::Pressed => color!(0xf69f4f),
        button::Status::Disabled => color!(0x8e7965),
        _ => GOLD,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: INK,
        border: Border::default().rounded(10),
        ..Default::default()
    }
}
fn ghost(_: &Theme, status: button::Status) -> button::Style {
    let bg = if status == button::Status::Hovered {
        PANEL
    } else {
        Color::TRANSPARENT
    };
    button::Style {
        background: Some(bg.into()),
        text_color: MUTED,
        border: Border::default().rounded(8),
        ..Default::default()
    }
}
fn label(s: &str) -> iced::widget::Text<'_> {
    text(s).font(MED).size(14).color(MUTED)
}
fn action<'a>(s: &'a str, msg: Message, bright: bool) -> Ui<'a> {
    button(text(s).size(15).font(BOLD))
        .padding([11, 20])
        .style(if bright { primary } else { control })
        .on_press(msg)
        .into()
}
fn tool<'a>(graphic: &str, hint: &'a str, msg: Message) -> Ui<'a> {
    tooltip(
        button(icon(graphic, 21.))
            .padding(10)
            .style(ghost)
            .on_press(msg),
        text(hint).size(14),
        tooltip::Position::Bottom,
    )
    .style(|_| container::Style {
        background: Some(LINE.into()),
        text_color: Some(FG),
        border: Border::default().rounded(6),
        ..Default::default()
    })
    .padding(8)
    .into()
}
fn dot(color: Color) -> Ui<'static> {
    container(space().width(8).height(8))
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border::default().rounded(5),
            ..Default::default()
        })
        .into()
}

impl App {
    fn header(&self) -> Ui<'_> {
        let account = if let Some(a) = &self.account {
            button(
                row![dot(color!(0x68d9b2)), text(&a.name).size(15).font(MED)]
                    .align_y(Center)
                    .spacing(10),
            )
            .on_press(Message::Go(Page::Account))
        } else {
            button(
                row![icon(MS, 17.), text("Войти в Microsoft").size(15).font(MED)]
                    .align_y(Center)
                    .spacing(10),
            )
            .on_press(Message::Login)
        };
        let left: Ui = if self.page == Page::Home {
            row![icon(MARK, 33.), text("MineRust").font(BOLD).size(24)]
                .align_y(Center)
                .spacing(11)
                .into()
        } else {
            button(
                row![icon(BACK, 21.), text("Назад").size(16).font(MED)]
                    .align_y(Center)
                    .spacing(8),
            )
            .style(ghost)
            .padding([9, 12])
            .on_press(Message::Go(if self.page == Page::Registration {
                Page::Account
            } else {
                Page::Home
            }))
            .into()
        };
        let right: Ui = if self.page == Page::Home {
            row![
                tool(FOLDER, "Папка MineRust", Message::Folder),
                tool(SETTINGS, "Настройки", Message::Go(Page::Settings)),
                space().width(5),
                account.padding([10, 16]).style(control)
            ]
            .spacing(6)
            .align_y(Center)
            .into()
        } else {
            row![icon(MARK, 27.), text("MineRust").size(20).font(BOLD)]
                .spacing(9)
                .align_y(Center)
                .into()
        };
        container(row![left, space::horizontal(), right].align_y(Center))
            .padding([0, 32])
            .center_y(75)
            .into()
    }

    fn home(&self) -> Ui<'_> {
        let art = image(self.landscape.clone())
            .content_fit(ContentFit::Cover)
            .width(Fill)
            .height(Fill);
        let title = column![
            text("Minecraft")
                .font(Font {
                    weight: font::Weight::Black,
                    ..FONT
                })
                .size(65)
                .color(Color::WHITE),
            row![
                container(space().width(35).height(3)).style(|_| container::background(GOLD)),
                text("J A V A    E D I T I O N")
                    .size(17)
                    .font(BOLD)
                    .color(color!(0xffcd94))
            ]
            .spacing(14)
            .align_y(Center)
        ]
        .spacing(3);
        let hero = stack![
            art,
            container(title).center_y(Fill).width(Fill).padding([0, 52])
        ]
        .width(Fill)
        .height(Fill)
        .clip(true);
        let choice = pick_list(self.releases.as_slice(), self.selected(), Message::Select)
            .text_size(18)
            .font(MED)
            .padding([11, 15])
            .width(215)
            .handle(pick_list::Handle::Arrow {
                size: Some(Pixels(11.)),
            })
            .menu_height(275)
            .placeholder("Выбор версии")
            .style(|_, _| pick_list::Style {
                background: PANEL.into(),
                text_color: FG,
                handle_color: MUTED,
                placeholder_color: MUTED,
                border: border(LINE, 9.),
            })
            .menu_style(|_| overlay::menu::Style {
                background: PANEL.into(),
                text_color: FG,
                selected_text_color: GOLD,
                selected_background: LINE.into(),
                border: border(LINE, 8.),
                shadow: Default::default(),
            });
        let java = self
            .plan
            .as_ref()
            .map(|plan| format!("Java {}", plan.version.java_version.major_version))
            .unwrap_or_else(|| "Java".into());
        let info = |graphic: &str, title: &'static str, value: String| -> Ui<'static> {
            button(
                column![
                    label(title),
                    row![icon(graphic, 20.), text(value).font(MED).size(17).color(FG)]
                        .spacing(10)
                        .align_y(Center)
                        .height(45)
                ]
                .spacing(7),
            )
            .style(ghost)
            .on_press(Message::Go(Page::Settings))
            .padding([0, 10])
            .into()
        };
        let launch: Ui = if self.abort.is_some() {
            button(text("Отменить").font(BOLD).size(18).center())
                .width(219)
                .height(60)
                .style(control)
                .on_press(Message::Cancel)
                .into()
        } else {
            let caption = if self.job == Some(Job::Game) {
                "Игра запущена"
            } else {
                "Играть"
            };
            button(
                container(
                    row![icon(PLAY, 23.), text(caption).size(21).font(BOLD)]
                        .spacing(12)
                        .align_y(Center),
                )
                .center(Fill),
            )
            .style(primary)
            .width(219)
            .height(60)
            .on_press_maybe((self.plan.is_some() && self.job.is_none()).then_some(Message::Play))
            .into()
        };
        let controls = row![
            column![label("Версия игры"), choice].spacing(7),
            space::horizontal(),
            info(CUP, "Среда Java", java),
            space::horizontal(),
            info(MEMORY, "Память", format!("{} ГБ", self.prefs.memory_gb)),
            space::horizontal(),
            launch
        ]
        .align_y(Center);
        column![
            hero,
            container(controls).width(Fill).padding(Padding {
                left: 36.,
                right: 36.,
                top: 24.,
                bottom: 22.
            })
        ]
        .height(Fill)
        .into()
    }

    fn settings(&self) -> Ui<'_> {
        let prefs = &self.draft;
        let java = self
            .plan
            .as_ref()
            .map(|plan| format!("Java {} x64", plan.version.java_version.major_version))
            .unwrap_or_else(|| "Java".into());
        let edit = text_input("Автоматически по версии игры", &prefs.java_path)
            .style(input)
            .padding(12)
            .size(16)
            .on_input(Message::EditJava);
        let check = button(
            text(if prefs.java_path.is_empty() {
                "Установить Java"
            } else {
                "Проверить Java"
            })
            .font(MED)
            .size(15),
        )
        .padding([12, 18])
        .style(control)
        .on_press_maybe(
            (self.plan.is_some() && self.job.is_none() && prefs.java_path == self.prefs.java_path)
                .then_some(Message::InstallJava),
        );
        let form=column![
            text("Настройки").font(BOLD).size(32),
            column![row![label("Память для игры"),space::horizontal(),text(format!("{} ГБ",prefs.memory_gb)).size(18).color(GOLD).font(BOLD)].align_y(Center),
                slider(1..=16,prefs.memory_gb,Message::Memory).style(|theme,status|{
                    let mut style=slider::default(theme,status);
                    style.rail.backgrounds=(GOLD.into(),LINE.into());
                    style.handle.background=GOLD.into();
                    style
                })
            ].spacing(12),
            column![label("Путь к java.exe"),row![edit,check].spacing(12).align_y(Center),
                text(format!("Для Minecraft {} требуется {java}. Оставьте поле пустым для автоматической установки.",prefs.version)).size(14).color(MUTED)
            ].spacing(9),
            row![action("Аккаунт Microsoft",Message::Go(Page::Account),false),space::horizontal(),action("Сохранить",Message::Save(false),true)].align_y(Center)
        ].spacing(27).max_width(730);
        scrollable(container(form).padding([18, 30]).center_x(Fill))
            .height(Fill)
            .into()
    }

    fn account(&self) -> Ui<'_> {
        let mut form = column![text("Аккаунт Microsoft").font(BOLD).size(32)]
            .spacing(20)
            .max_width(730);
        if let Some(user) = &self.account {
            form = form.push(
                row![
                    dot(color!(0x68d9b2)),
                    text(format!("Вход выполнен · {}", user.name))
                        .font(MED)
                        .size(19),
                    space::horizontal(),
                    action("Выйти", Message::Logout, false)
                ]
                .align_y(Center)
                .spacing(10),
            );
        } else if self.prefs.client_id.is_empty() {
            form = form
                .push(row![dot(GOLD), text("Вход в этой сборке пока не настроен").font(MED).size(19)]
                    .align_y(Center).spacing(10))
                .push(text("Разработчику нужно подключить MineRust к сервисам Microsoft и Minecraft. После этого для входа будет достаточно личного аккаунта с Minecraft Java Edition. Игрокам регистрироваться в Azure не нужно.")
                    .size(16).color(MUTED));
        } else {
            form = form
                .push(text("В браузере выберите личный аккаунт Microsoft с доступом к Minecraft Java Edition.").size(16).color(MUTED))
                .push(row![
                    action("Войти в Microsoft", Message::Login, true),
                    action("Сбросить сохранённый вход", Message::Logout, false)
                ].spacing(12));
        }
        let form = form.push(action(
            "Настройка приложения для разработчика",
            Message::Go(Page::Registration),
            false,
        ));
        scrollable(container(form).padding([18, 30]).center_x(Fill))
            .height(Fill)
            .into()
    }

    fn registration(&self) -> Ui<'_> {
        let form = column![
            text("Настройка входа MineRust").font(BOLD).size(32),
            text("Для MineRust нужен один ID настольного приложения. В Microsoft Entra выберите личные аккаунты и адрес возврата http://localhost. Затем запросите доступ к Minecraft Services.").size(16).color(MUTED),
            row![
                action("1. Регистрация в Entra",Message::Link("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade"),false),
                action("2. Доступ к Minecraft API",Message::Link("https://aka.ms/mce-reviewappid"),false)
            ].spacing(12)
        ].spacing(20).max_width(730);
        let field = text_input(
            "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx",
            &self.draft.client_id,
        )
        .style(input)
        .padding(12)
        .size(16)
        .on_input(Message::EditId);
        let form=form.push(column![label("Application (client) ID"),field,text("Укажите публичный ID MineRust из раздела «Обзор». Пароль и Client Secret сюда вводить нельзя.").size(14).color(MUTED)].spacing(9))
            .push(row![action("Сохранить",Message::Save(false),false),space::horizontal(),action("Сохранить и войти",Message::Save(true),true)].align_y(Center));
        scrollable(container(form).padding([18, 30]).center_x(Fill))
            .height(Fill)
            .into()
    }

    fn footer(&self) -> Ui<'_> {
        let mut progress = 0.;
        let (color, status) = match self.job {
            Some(Job::Login) => (GOLD, "Завершите вход в браузере Microsoft".into()),
            Some(Job::Restore) => (GOLD, "Проверяем сессию Microsoft…".into()),
            Some(Job::Game) => (GOLD, "Игра запущена".into()),
            Some(job @ (Job::Inspect | Job::Download | Job::Java)) => {
                let (fraction, message) = install_status(job, self.progress.snapshot());
                progress = fraction;
                (GOLD, message)
            }
            _ if self.error.is_some() => (color!(0xff998f), self.error.clone().unwrap_or_default()),
            _ if self.loading => (GOLD, "Загружаем данные Mojang…".into()),
            _ if self.notice.is_some() => {
                (color!(0x6adabb), self.notice.clone().unwrap_or_default())
            }
            _ if self.plan.is_some() => {
                let size = self.plan.as_ref().map_or(0, |p| p.size());
                (
                    color!(0x6adabb),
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
            .girth(2)
            .style(|_| progress_bar::Style {
                background: LINE.into(),
                bar: GOLD.into(),
                border: Border::default(),
            });
        let right: Ui = if self.abort.is_some() && self.page != Page::Home {
            action("Отменить", Message::Cancel, false)
        } else if self.page == Page::Home && self.job.is_none() {
            let check = button(text("Проверить файлы").size(14).font(MED))
                .padding([7, 9])
                .style(ghost)
                .on_press_maybe(self.plan.is_some().then_some(Message::Inspect));
            let refresh = button(
                row![icon(RELOAD, 16.), text("Обновить").size(14).font(MED)]
                    .align_y(Center)
                    .spacing(8),
            )
            .padding([7, 9])
            .style(ghost)
            .on_press_maybe((!self.loading).then_some(Message::Reload));
            row![check, refresh].spacing(5).align_y(Center).into()
        } else {
            space().into()
        };
        let status = text(status)
            .width(Fill)
            .size(14)
            .color(if self.error.is_some() { color } else { MUTED });
        column![
            bar,
            container(row![dot(color), status, right].spacing(11).align_y(Center))
                .center_y(53)
                .padding([0, 31])
        ]
        .into()
    }
    pub(super) fn view(&self) -> Ui<'_> {
        column![
            self.header(),
            match self.page {
                Page::Home => self.home(),
                Page::Settings => self.settings(),
                Page::Account => self.account(),
                Page::Registration => self.registration(),
            },
            self.footer()
        ]
        .into()
    }
}

pub(super) fn install_status(job: Job, stage: Stage) -> (f32, String) {
    let subject = if job == Job::Java { "Java" } else { "игры" };
    match stage {
        Stage::Preparing => (0., "Подготовка…".into()),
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
        Stage::Ready if job == Job::Java => (1., "Проверка установленной Java…".into()),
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
