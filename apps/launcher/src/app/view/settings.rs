use super::*;
use iced::widget::{column, toggler};

fn screen<'a>(content: impl Into<Ui<'a>>) -> Ui<'a> {
    let area = container(content).width(Fill).max_width(802);
    column![
        separator(),
        scrollable(container(area).center_x(Fill).padding([18, 32])).height(Fill)
    ]
    .height(Fill)
    .into()
}

fn heading(title: &'static str) -> Ui<'static> {
    text(title).size(25).font(BOLD).into()
}

impl App {
    fn switch(&self, key: OptionKey, value: bool, enabled: bool) -> Ui<'static> {
        let enabled = enabled && self.job.is_none();
        toggler(value)
            .size(19)
            .on_toggle_maybe(enabled.then_some(move |value| Message::Toggle(key, value)))
            .style(move |theme, status| {
                let mut style = toggler::default(theme, status);
                let hover = matches!(status, toggler::Status::Hovered { .. });
                style.background = match (value && enabled, hover) {
                    (true, true) => color!(0xd4d4d8),
                    (true, false) => ACCENT,
                    (false, true) => color!(0x52525b),
                    _ => color!(0x3f3f46),
                }
                .into();
                style.foreground = if !enabled {
                    MUTED
                } else if value {
                    INK
                } else {
                    FG
                }
                .into();
                style
            })
            .into()
    }

    fn window_settings(&self) -> Ui<'_> {
        let option = |key, value, enabled, title: &'static str, desc: &'static str| {
            row![
                column![
                    text(title).size(15).font(MED),
                    text(desc).size(13).color(MUTED)
                ]
                .width(Fill)
                .spacing(2),
                self.switch(key, value, enabled)
            ]
            .spacing(18)
            .align_y(Center)
        };
        let prefs = &self.draft;
        let mut rows = column![
            option(
                OptionKey::Minimize,
                prefs.minimize_on_launch,
                true,
                "Сворачивать при запуске игры",
                "MineRust останется на панели задач."
            ),
            separator(),
            option(
                OptionKey::Restore,
                prefs.restore_on_exit,
                true,
                "Возвращать окно после игры",
                "При ошибке окно всегда открывается с описанием проблемы."
            ),
        ]
        .spacing(13);
        if cfg!(windows) {
            rows = rows
                .push(separator())
                .push(option(
                    OptionKey::Tray,
                    prefs.close_to_tray,
                    true,
                    "Скрывать в трей при закрытии",
                    "Нажмите на значок в трее, чтобы открыть окно или выйти.",
                ))
                .push(separator())
                .push(option(
                    OptionKey::Remember,
                    prefs.remember_window,
                    true,
                    "Запоминать размер и положение",
                    "При следующем запуске окно откроется на том же месте.",
                ));
        }
        container(rows).padding([16, 20]).style(panel).into()
    }

    fn download_settings(&self) -> Ui<'_> {
        let limit = self.draft.download_mib;
        let mut choices = row![].spacing(7);
        for n in [0, 1, 5, 10, 25, 50, 100] {
            let label = if n == 0 {
                "Без лимита".into()
            } else {
                n.to_string()
            };
            choices = choices.push(
                button(text(label).size(14).font(MED))
                    .padding([7, 13])
                    .style(if limit == n { primary } else { control })
                    .on_press_maybe(self.job.is_none().then_some(Message::DownloadLimit(n))),
            );
        }
        let value = if limit == 0 {
            String::new()
        } else {
            limit.to_string()
        };
        let speed = row![
            column![
                text("Скорость загрузки").size(16).font(MED),
                text("Общий лимит для файлов игры и Java")
                    .color(MUTED)
                    .size(14)
            ]
            .spacing(4),
            space::horizontal(),
            text_input("∞", &value)
                .style(input)
                .size(15)
                .width(78)
                .padding([8, 12])
                .on_input_maybe(self.job.is_none().then_some(move |s: String| {
                    if s.is_empty() {
                        Message::DownloadLimit(0)
                    } else {
                        Message::DownloadLimit(s.parse().unwrap_or(limit))
                    }
                })),
            text("МиБ/с").color(MUTED).size(14)
        ]
        .spacing(10)
        .align_y(Center);
        container(column![
            speed,choices,
            label("Можно ввести от 1 до 1024 МиБ/с. Пустое поле снимает ограничение."),
            separator(),
            text("При обрыве связи").size(15).font(MED),
            text("MineRust повторит запрос автоматически. Если закрыть лаунчер, установку игры можно продолжить во вкладке «Версии».").size(14).color(MUTED)
        ].spacing(12)).padding([16,20]).style(panel).width(Fill).into()
    }

    fn memory(&self) -> Ui<'_> {
        let n = self.draft.memory_gb;
        let step = |icon_name: &str, caption: &'static str, value: u32| {
            hint(
                button(icon(icon_name, 16.))
                    .padding(8)
                    .style(control)
                    .on_press_maybe(
                        (self.job.is_none() && (1..=16).contains(&value))
                            .then_some(Message::Memory(value)),
                    ),
                caption,
            )
        };
        let buttons = row![
            step(MINUS, "Уменьшить на 1 ГБ", n.saturating_sub(1)),
            text(format!("{n} ГБ"))
                .size(17)
                .font(BOLD)
                .width(62)
                .center(),
            step(PLUS, "Увеличить на 1 ГБ", n + 1)
        ]
        .spacing(3)
        .align_y(Center);
        let slider = slider(1..=16, n, Message::Memory)
            .default(4u32)
            .height(22)
            .style(|theme, status| {
                let mut style = slider::default(theme, status).with_circular_handle(8);
                style.rail.backgrounds = (ACCENT.into(), LINE.into());
                style.rail.width = 4.;
                style.rail.border = Border::default().rounded(3);
                style.handle.background = ACCENT.into();
                style.handle.border_color = color!(0xd4d4d8);
                style.handle.border_width = 1.;
                style
            });
        let auto = self.draft.auto_memory;
        let ram = self.memory;
        let gb = |value| {
            if ram.total == 0 {
                "—".into()
            } else {
                format!("{:.1} ГБ", value as f64 / (1_u64 << 30) as f64).replace('.', ",")
            }
        };
        let limit = ram.limit(&self.draft);
        let metric = |name: &'static str, value: String| {
            column![label(name), text(value).size(23).font(MED)]
                .spacing(4)
                .width(Fill)
        };
        let metrics = row![
            metric("Лимит игры", format!("{limit} ГБ")),
            divider(36.),
            metric("Доступно сейчас", gb(ram.available)),
            divider(36.),
            metric("Всего на ПК", gb(ram.total))
        ]
        .spacing(26)
        .align_y(Center);
        let help = if auto {
            "MineRust подберёт лимит перед запуском игры.".to_owned()
        } else {
            format!("Рекомендуемый лимит сейчас — {} ГБ.", ram.recommended())
        };
        let mut rows = column![
            metrics,
            separator(),
            row![
                column![
                    text("Подбирать память автоматически").size(15).font(MED),
                    text(help).size(13).color(MUTED)
                ]
                .width(Fill)
                .spacing(3),
                self.switch(OptionKey::AutoMemory, auto, true)
            ]
            .align_y(Center)
            .spacing(10)
        ]
        .spacing(20);
        if !auto {
            rows = rows.push(
                row![label("1 ГБ"), slider, label("16 ГБ"), buttons]
                    .align_y(Center)
                    .spacing(18),
            );
        }
        if let Some(warning) = ram.warning(&self.draft) {
            rows = rows.push(
                row![dot(WARN), text(warning).size(13).color(WARN).width(Fill)]
                    .align_y(Center)
                    .spacing(8),
            );
        }
        container(rows).padding(20).style(panel).into()
    }
    fn settings_tab(&self, section: Section, glyph: &str, name: &'static str) -> Ui<'static> {
        let active = section == self.section;
        let symbol = if active {
            accent(glyph, 16.)
        } else {
            icon(glyph, 16.)
        };
        button(
            row![symbol, text(name).size(14).font(MED)]
                .align_y(Center)
                .spacing(8),
        )
        .padding([7, 13])
        .style(move |theme, status| {
            let mut style = ghost(theme, status);
            if active {
                style.background = Some(color!(0x353539).into());
                style.text_color = ACCENT;
            }
            style
        })
        .on_press_maybe((!active && self.can_browse()).then_some(Message::Section(section)))
        .into()
    }

    pub(super) fn settings(&self) -> Ui<'_> {
        let top = row![
            heading("Настройки"),
            space::horizontal(),
            self.update_controls()
        ]
        .align_y(Center);
        let tabs = container(
            row![
                self.settings_tab(Section::Memory, MEMORY, "Память"),
                self.settings_tab(Section::Java, CUP, "Менеджер Java"),
                self.settings_tab(Section::Downloads, TRANSFER, "Загрузки"),
                self.settings_tab(Section::Window, SETTINGS, "Поведение окна"),
            ]
            .align_y(Center)
            .spacing(3),
        )
        .padding(3)
        .style(|_| container::Style {
            background: Some(SUBTLE.into()),
            border: Border::default().rounded(9),
            ..Default::default()
        });
        let form = match self.section {
            Section::Memory => self.memory(),
            Section::Java => self.java_settings(),
            Section::Downloads => self.download_settings(),
            Section::Window => self.window_settings(),
        };
        let account = button(
            row![
                icon(MS, 16.),
                text("Аккаунт Microsoft").size(14).font(MED),
                icon(NEXT, 16.)
            ]
            .align_y(Center)
            .spacing(10),
        )
        .padding([11, 6])
        .style(ghost)
        .on_press_maybe(self.job.is_none().then_some(Message::Go(Page::Account)));
        let actions = row![
            account,
            space::horizontal(),
            button(text("Отмена").size(14).font(MED))
                .padding([9, 15])
                .style(ghost)
                .on_press_maybe(self.job.is_none().then_some(Message::Go(Page::Home))),
            button(text("Сохранить").size(14).font(MED))
                .padding([9, 18])
                .style(primary)
                .on_press_maybe(self.job.is_none().then_some(Message::Save(false)))
        ]
        .align_y(Center)
        .spacing(10);
        fn area(content: Ui<'_>) -> Ui<'_> {
            container(container(content).width(Fill).max_width(802))
                .center_x(Fill)
                .padding(padding::horizontal(32))
                .into()
        }
        column![
            separator(),
            space().height(18),
            area(column![top, tabs].spacing(14).into()),
            space().height(16),
            scrollable(area(form)).height(Fill).id("settings-form"),
            area(
                column![
                    separator(),
                    container(actions).padding(padding::vertical(12))
                ]
                .into()
            ),
        ]
        .height(Fill)
        .into()
    }

    pub(super) fn account(&self) -> Ui<'_> {
        let mut info = column![].spacing(16);
        if let Some(user) = &self.account {
            info = info.push(
                row![
                    dot(OK),
                    text(&user.name).size(19).font(BOLD),
                    space::horizontal(),
                    action("Выйти", Message::Logout, false)
                ]
                .align_y(Center)
                .spacing(10),
            );
        } else if self.prefs.client_id.is_empty() {
            info = info.push(row![dot(WARN),text("Вход в этой сборке пока не настроен").font(MED).size(18)]
                    .align_y(Center).spacing(10))
                .push(text("Разработчику нужно подключить MineRust к сервисам Microsoft и Minecraft. Игроку достаточно личного аккаунта с доступом к Java Edition.").size(15).color(MUTED));
        } else {
            info = info.push(row![icon(MS,21.),text("Вход через Microsoft").size(18).font(MED)].align_y(Center).spacing(12))
                .push(text("В браузере выберите личный аккаунт Microsoft с доступом к Minecraft Java Edition. После входа вернитесь в MineRust.").size(15).color(MUTED))
                .push(row![
                    action("Войти в Microsoft",Message::Login,true),
                    action("Сбросить сохранённый вход",Message::Logout,false)
                ].spacing(12));
        }
        let dev = button(
            row![
                icon(CODE, 19.),
                text("Настройка приложения для разработчика")
                    .font(MED)
                    .size(15),
                space::horizontal(),
                icon(NEXT, 18.)
            ]
            .spacing(12)
            .align_y(Center),
        )
        .style(ghost)
        .padding([12, 6])
        .on_press(Message::Go(Page::Registration));
        screen(
            column![
                heading("Аккаунт Microsoft"),
                container(info).width(Fill).style(panel).padding(24),
                dev
            ]
            .spacing(20),
        )
    }

    pub(super) fn registration(&self) -> Ui<'_> {
        let back = button(
            row![
                icon(BACK, 18.),
                text("Аккаунт Microsoft").font(MED).size(15)
            ]
            .align_y(Center)
            .spacing(9),
        )
        .on_press(Message::Go(Page::Account))
        .style(ghost)
        .padding([6, 0]);
        let link = |s: &'static str, url: &'static str| {
            button(
                row![text(s).size(15).font(MED), icon(EXTERNAL, 17.)]
                    .align_y(Center)
                    .spacing(10),
            )
            .on_press(Message::Link(url))
            .style(control)
            .padding([11, 14])
        };
        let field = text_input(
            "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx",
            &self.draft.client_id,
        )
        .style(input)
        .padding(12)
        .size(16)
        .on_input(Message::EditId);
        let form = column![
            text("В Microsoft Entra выберите личные аккаунты и укажите адрес возврата http://localhost для настольного приложения. Затем запросите доступ к Minecraft Services.").size(15).color(MUTED),
            row![
                link("Регистрация в Entra","https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade"),
                link("Доступ к Minecraft API","https://aka.ms/mce-reviewappid")
            ].spacing(12),
            separator(),
            column![label("Application (client) ID"),field,
                text("Введите только публичный ID приложения. Пароль и Client Secret сюда вводить нельзя.").size(14).color(MUTED)
            ].spacing(9),
        ].spacing(18);
        screen(
            column![
                back,
                heading("Настройка входа MineRust"),
                container(form).width(Fill).style(panel).padding(24),
                row![
                    action("Сохранить", Message::Save(false), false),
                    space::horizontal(),
                    action("Сохранить и войти", Message::Save(true), true)
                ]
            ]
            .spacing(16),
        )
    }
}
