use super::*;
use crate::catalog::Release;
use iced::widget::column;

fn release_date(release: &Release) -> Option<String> {
    let months = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    let date = release.released.get(..10)?;
    let year = date.get(..4)?.parse::<u16>().ok()?;
    let month = date.get(5..7)?.parse::<usize>().ok()?.checked_sub(1)?;
    let day = date.get(8..)?.parse::<u8>().ok()?;
    Some(format!("{day} {} {year}", months.get(month)?))
}

impl App {
    fn title(&self) -> Ui<'_> {
        let edition = row![
            container(space().height(3).width(32)).style(|_| container::background(GOLD)),
            text("J A V A    E D I T I O N")
                .size(15)
                .font(BOLD)
                .color(color!(0xffce96))
        ]
        .spacing(13)
        .align_y(Center);
        let title = text("Minecraft")
            .size(70)
            .font(Font {
                weight: font::Weight::Black,
                ..FONT
            })
            .color(Color::WHITE);
        let mut details = row![
            icon(CUBE, 18.),
            text(format!("Версия {}", self.prefs.version))
                .font(MED)
                .size(16)
        ]
        .spacing(11)
        .align_y(Center);
        if let Some(date) = self.selected().and_then(release_date) {
            details = details
                .push(text("·").size(18).color(MUTED))
                .push(text(date).size(16).color(color!(0xd9e1f3)));
        }
        if let Some(entry) = self.library.find(&self.prefs.version) {
            let (state, color) = self.local_status(entry);
            details = details
                .push(dot(color))
                .push(text(state).size(15).font(MED).color(color));
        }
        let block = column![
            container(edition).padding(padding::left(4)),
            title,
            container(details).padding(padding::left(4).top(7))
        ]
        .spacing(2);
        container(block)
            .width(Fill)
            .center_y(Fill)
            .padding([0, 48])
            .style(|_| {
                let shade = color!(0x080f20);
                let fade = gradient::Linear::new(Degrees(90.))
                    .add_stop(0., shade.scale_alpha(0.75))
                    .add_stop(0.27, shade.scale_alpha(0.54))
                    .add_stop(0.60, shade.scale_alpha(0.));
                container::Style {
                    background: Some(fade.into()),
                    ..Default::default()
                }
            })
            .into()
    }

    fn versions(&self, picker: &versions::Picker) -> Ui<'_> {
        let matches = picker.matches(&self.releases, &self.prefs.version);
        let filter = text_input("Поиск по версии", &picker.query)
            .id(versions::SEARCH)
            .padding(padding::vertical(9).left(38).right(32))
            .size(15)
            .style(input)
            .on_input(Message::FilterVersions)
            .on_submit(Message::ConfirmVersion);
        let field = stack![
            filter,
            container(icon(FIND, 17.))
                .padding(padding::left(12))
                .center_y(Fill),
            container(
                button(icon(CLOSE, 16.))
                    .padding(5)
                    .style(ghost)
                    .on_press(Message::DismissVersions)
            )
            .align_right(Fill)
            .center_y(Fill)
            .padding(padding::right(7))
        ];
        let list: Ui = if matches.is_empty() {
            container(text("Версия не найдена").size(15).color(MUTED))
                .center(Fill)
                .into()
        } else {
            let entries = matches.into_iter().enumerate().map(|(index, release)| {
                let selected = release.id == self.prefs.version;
                let mark: Ui = if selected {
                    accent(TICK, 16.)
                } else {
                    space().width(16).into()
                };
                let info = if let Some(entry) = self.library.find(&release.id) {
                    let (status, color) = self.local_status(entry);
                    text(status).size(13).color(color)
                } else {
                    text(release_date(release).unwrap_or_default())
                        .size(13)
                        .color(MUTED)
                };
                let content = row![
                    mark,
                    text(&release.id)
                        .font(MED)
                        .size(16)
                        .color(if selected { GOLD } else { FG }),
                    space::horizontal(),
                    info,
                ]
                .align_y(Center)
                .spacing(10);
                let focused = index == picker.cursor;
                button(container(content).center_y(Fill))
                    .height(versions::ROW)
                    .width(Fill)
                    .padding([0, 10])
                    .on_press(Message::Select(release.clone()))
                    .style(move |theme, status| {
                        let mut style = ghost(theme, status);
                        if status == button::Status::Hovered {
                            style.background = Some(color!(0x344055).into());
                        } else if focused {
                            style.background = Some(color!(0x263144).into());
                        }
                        style
                    })
                    .into()
            });
            scrollable(column(entries).padding(padding::right(11)))
                .height(Fill)
                .id(versions::LIST)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(5).scroller_width(5),
                ))
                .into()
        };
        container(column![field, list].spacing(9))
            .padding(12)
            .width(314)
            .height(5. * versions::ROW + 72.)
            .style(|_| container::Style {
                background: Some(color!(0x151d2b).into()),
                border: border(color!(0x3c4860), 14.),
                ..Default::default()
            })
            .into()
    }

    pub(super) fn version_button(&self) -> Ui<'_> {
        let caption = column![
            label("Версия игры"),
            text(&self.prefs.version).size(19).font(BOLD)
        ]
        .spacing(2);
        let opened = self.picker.is_some();
        let body = row![
            icon(LAND, 42.),
            caption,
            space::horizontal(),
            icon(if opened { UP } else { DOWN }, 20.)
        ]
        .spacing(13)
        .align_y(Center);
        button(container(body).center_y(Fill))
            .on_press_maybe(
                (self.job.is_none() && !self.releases.is_empty())
                    .then_some(Message::ToggleVersions),
            )
            .width(243)
            .height(66)
            .padding([0, 15])
            .style(move |theme, status| {
                let mut style = control(theme, status);
                if opened {
                    style.border.color = GOLD;
                }
                style
            })
            .into()
    }

    fn resource(&self, symbol: &str, title: &'static str, value: String) -> Ui<'static> {
        let details = column![label(title), text(value).size(18).font(MED).color(FG)].spacing(3);
        button(row![icon(symbol, 23.), details].spacing(13).align_y(Center))
            .style(ghost)
            .padding([10, 14])
            .on_press_maybe(self.can_browse().then_some(if symbol == CUP {
                Message::Section(Section::Java)
            } else {
                Message::Go(Page::Settings)
            }))
            .into()
    }

    fn launch(&self) -> Ui<'_> {
        let busy = matches!(self.job, Some(Job::Starting | Job::Game));
        let cancel = self.abort.is_some();
        let (glyph, title, message) = if cancel {
            (CLOSE, "Отменить", Some(Message::Cancel))
        } else if self.job == Some(Job::Starting) {
            (PLAY, "Запуск…", None)
        } else if busy {
            (PLAY, "Игра запущена", None)
        } else {
            (
                PLAY,
                "Играть",
                (self.plan.is_some() && self.job.is_none()).then_some(Message::Play),
            )
        };
        let face = row![
            icon(glyph, if busy { 18. } else { 23. }),
            text(title).size(if busy { 18 } else { 22 }).font(BOLD)
        ]
        .spacing(13)
        .align_y(Center);
        button(container(face).center(Fill))
            .width(220)
            .height(66)
            .style(if cancel { control } else { primary })
            .on_press_maybe(message)
            .into()
    }

    pub(super) fn home(&self) -> Ui<'_> {
        let art = image(self.landscape.clone())
            .content_fit(ContentFit::Cover)
            .width(Fill)
            .height(Fill);
        // The tiny-skia renderer clips overlay layers to the banner's viewport.
        let hero = stack![space().width(Fill).height(Fill), art]
            .extend(self.picker.is_none().then(|| self.title()))
            .extend(
                self.picker
                    .is_none()
                    .then(|| self.update_banner())
                    .flatten(),
            )
            .width(Fill)
            .height(Fill)
            .clip(true);
        let java = self
            .plan
            .as_ref()
            .map(|plan| format!("Java {}", plan.version.java_version.major_version))
            .unwrap_or_else(|| "—".into());
        let controls = row![
            self.version_button(),
            space::horizontal(),
            self.resource(CUP, "Среда Java", java),
            space::horizontal(),
            divider(36.),
            space::horizontal(),
            self.resource(
                MEMORY,
                "Память",
                format!("{} ГБ", self.memory.limit(&self.prefs))
            ),
            space::horizontal(),
            self.launch()
        ]
        .align_y(Center);
        let bottom = container(controls)
            .width(Fill)
            .padding(padding::horizontal(EDGE).vertical(21));
        self.with_picker(column![hero, bottom].height(Fill).into())
    }

    pub(super) fn with_picker<'a>(&'a self, base: Ui<'a>) -> Ui<'a> {
        if let Some(picker) = &self.picker {
            let dismiss =
                mouse_area(space().width(Fill).height(Fill)).on_press(Message::DismissVersions);
            let menu = container(opaque(self.versions(picker)));
            let menu = if self.page == Page::Library {
                menu.align_top(Fill).padding(padding::left(EDGE).top(108))
            } else {
                menu.align_bottom(Fill)
                    .padding(padding::left(EDGE).bottom(98))
            };
            stack![base, opaque(dismiss), menu].into()
        } else {
            base
        }
    }
}
