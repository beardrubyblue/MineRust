use super::*;
use iced::widget::column;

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

fn section(symbol: &str, title: &'static str) -> Ui<'static> {
    row![accent(symbol, 21.), text(title).size(17).font(MED)]
        .spacing(11)
        .align_y(Center)
        .into()
}

impl App {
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
        column![
            row![
                section(MEMORY, "Память для игры"),
                space::horizontal(),
                buttons
            ]
            .align_y(Center),
            row![label("1 ГБ"), slider, label("16 ГБ")]
                .align_y(Center)
                .spacing(18)
        ]
        .spacing(14)
        .into()
    }

    fn java_settings(&self) -> Ui<'_> {
        let path = &self.draft.java_path;
        let automatic = path.trim().is_empty();
        let same_path = self.prefs.java_path == *path;
        let java = self
            .plan
            .as_ref()
            .map(|plan| format!("Java {} x64", plan.version.java_version.major_version))
            .unwrap_or_else(|| "Java x64".into());
        let title = row![
            section(CUP, "Среда Java"),
            space::horizontal(),
            text(java).size(15).font(MED).color(MUTED)
        ]
        .align_y(Center);
        let edit = text_input("Автоматически по версии игры", path)
            .style(input)
            .padding(12)
            .size(15)
            .on_input_maybe(self.job.is_none().then_some(Message::EditJava));
        let check = button(
            text(if automatic {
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
            (self.plan.is_some() && self.job.is_none() && same_path)
                .then_some(Message::InstallJava),
        );
        let help: Ui = if automatic {
            text("MineRust установит Java при запуске. Чтобы использовать свою версию, укажите путь к java.exe.")
                .size(14).color(MUTED).into()
        } else {
            let note = if same_path {
                "Используется выбранный java.exe."
            } else {
                "Сохраните путь перед проверкой Java."
            };
            row![
                text(note).size(14).color(MUTED),
                space::horizontal(),
                button(
                    text("Выбирать автоматически")
                        .size(14)
                        .font(MED)
                        .color(GOLD)
                )
                .padding(3)
                .style(ghost)
                .on_press_maybe(
                    self.job
                        .is_none()
                        .then_some(Message::EditJava(String::new()))
                )
            ]
            .align_y(Center)
            .into()
        };
        column![title, row![edit, check].spacing(12).align_y(Center), help]
            .spacing(12)
            .into()
    }

    pub(super) fn settings(&self) -> Ui<'_> {
        let top = row![
            heading("Настройки"),
            space::horizontal(),
            text(format!("Minecraft {}", self.prefs.version))
                .font(MED)
                .size(15)
                .color(MUTED)
        ]
        .align_y(Center);
        let form = container(column![self.memory(), separator(), self.java_settings()].spacing(18))
            .padding(20)
            .style(panel);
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
        screen(column![top, form, actions].spacing(16))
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
