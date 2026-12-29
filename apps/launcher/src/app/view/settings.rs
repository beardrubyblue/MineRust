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
    text(title).size(30).font(BOLD).into()
}

impl App {
    fn switch(&self, key: OptionKey, value: bool, enabled: bool) -> Ui<'static> {
        let enabled = enabled && self.job.is_none();
        toggler(value)
            .size(22)
            .on_toggle_maybe(enabled.then_some(move |value| Message::Toggle(key, value)))
            .style(move |theme, status| {
                let mut style = toggler::default(theme, status);
                let hover = matches!(status, toggler::Status::Hovered { .. });
                style.background = match (value && enabled, hover) {
                    (true, true) => color!(0xffce98),
                    (true, false) => GOLD,
                    (false, true) => color!(0x536580),
                    _ => color!(0x39465d),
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
                    text(title).size(16).font(MED),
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
                "После запуска Minecraft окно свернётся на панель задач."
            ),
            separator(),
            option(
                OptionKey::Restore,
                prefs.restore_on_exit,
                true,
                "Возвращать окно после игры",
                "При ошибке запуска окно вернётся в любом случае."
            ),
        ]
        .spacing(8);
        if cfg!(windows) {
            rows = rows
                .push(separator())
                .push(option(
                    OptionKey::Tray,
                    prefs.close_to_tray,
                    true,
                    "Закрывать в трей",
                    "Кнопка × скроет окно. Открыть MineRust или выйти можно через значок в трее.",
                ))
                .push(separator())
                .push(option(
                    OptionKey::Remember,
                    prefs.remember_window,
                    true,
                    "Запоминать размер и положение",
                    "При следующем запуске окно откроется на прежнем месте.",
                ));
        }
        container(rows).padding([12, 20]).style(panel).into()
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
                style.rail.backgrounds = (GOLD.into(), LINE.into());
                style.rail.width = 5.;
                style.rail.border = Border::default().rounded(3);
                style.handle.background = GOLD.into();
                style.handle.border_color = color!(0xffce98);
                style.handle.border_width = 1.;
                style
            });
        let auto = self.draft.auto_memory;
        let ram = self.memory;
        let stats = |name: &'static str, value: String, color| {
            column![label(name), text(value).size(23).font(BOLD).color(color)]
                .spacing(2)
                .width(Fill)
        };
        let gb = |value| {
            if ram.total == 0 {
                "—".into()
            } else {
                format!("{:.1} ГБ", value as f64 / (1_u64 << 30) as f64).replace('.', ",")
            }
        };
        let mut rows = column![
            row![
                stats("Всего на ПК", gb(ram.total), FG), divider(38.),
                stats("Доступно сейчас", gb(ram.available), FG), divider(38.),
                stats("Лимит игры", format!("{} ГБ", ram.limit(&self.draft)), GOLD)
            ].spacing(26).align_y(Center),
            separator(),
            row![
                column![
                    text("Подбирать память автоматически").size(16).font(MED),
                    text(format!("Перед запуском MineRust проверит свободную память. Сейчас рекомендуем {} ГБ.", ram.recommended()))
                        .size(13).color(MUTED)
                ].width(Fill).spacing(3),
                self.switch(OptionKey::AutoMemory, auto, true)
            ].align_y(Center).spacing(10)
        ].spacing(14);
        if !auto {
            rows = rows.push(
                row![label("1 ГБ"), slider, label("16 ГБ"), buttons]
                    .align_y(Center)
                    .spacing(18),
            );
        }
        let warning = ram.warning(&self.draft);
        let note = warning.unwrap_or(
            "Лимит задаёт максимум для Java. Игра будет занимать память по мере необходимости.",
        );
        rows = rows.push(
            row![
                dot(if warning.is_some() { GOLD } else { OK }),
                text(note)
                    .size(14)
                    .color(if warning.is_some() { GOLD } else { MUTED })
                    .width(Fill)
            ]
            .align_y(Center)
            .spacing(8),
        );
        container(rows).padding([18, 20]).style(panel).into()
    }

    fn settings_tab(&self, section: Section, glyph: &str, name: &'static str) -> Ui<'static> {
        let active = section == self.section;
        let symbol = if active {
            accent(glyph, 18.)
        } else {
            icon(glyph, 18.)
        };
        button(
            row![symbol, text(name).size(15).font(MED)]
                .align_y(Center)
                .spacing(8),
        )
        .padding([8, 14])
        .style(move |theme, status| {
            let mut style = ghost(theme, status);
            if active {
                style.background = Some(color!(0x342b26).into());
                style.text_color = GOLD;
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
        let tabs = row![
            self.settings_tab(Section::Memory, MEMORY, "Память"),
            self.settings_tab(Section::Java, CUP, "Менеджер Java"),
            self.settings_tab(Section::Window, SETTINGS, "Поведение окна"),
        ]
        .align_y(Center)
        .spacing(6);
        let form = match self.section {
            Section::Memory => self.memory(),
            Section::Java => self.java_settings(),
            Section::Window => self.window_settings(),
        };
        let account = button(
            row![
                icon(MS, 16.),
                text("Аккаунт Microsoft").size(15).font(MED),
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
            button(text("Отмена").size(15).font(MED))
                .padding([11, 19])
                .style(ghost)
                .on_press_maybe(self.job.is_none().then_some(Message::Go(Page::Home))),
            button(text("Сохранить").size(15).font(BOLD))
                .padding([11, 23])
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
            space().height(12),
            area(column![top, tabs].spacing(8).into()),
            space().height(12),
            scrollable(area(form)).height(Fill).id("settings-form"),
            area(container(actions).padding(padding::vertical(10)).into()),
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
            info = info.push(row![dot(GOLD),text("Вход в этой сборке пока не настроен").font(MED).size(18)]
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
