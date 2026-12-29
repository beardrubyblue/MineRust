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
        let edition = container(
            row![accent(CUBE, 14.), text("Java Edition").size(13).font(MED)]
                .spacing(7)
                .align_y(Center),
        )
        .padding([5, 10])
        .style(|_| container::Style {
            background: Some(BG.scale_alpha(0.52).into()),
            border: border(Color::WHITE.scale_alpha(0.18), 7.),
            ..Default::default()
        });
        let mut details = row![
            text(format!("Версия {}", self.prefs.version))
                .font(MED)
                .size(15)
        ]
        .spacing(10)
        .align_y(Center);
        if let Some(entry) = self.library.find(&self.prefs.version) {
            let (state, color) = self.local_status(entry);
            details = details.push(dot(color)).push(text(state).size(14));
        } else if let Some(date) = self.selected().and_then(release_date) {
            details = details.push(text("·")).push(text(date).size(15));
        }
        let block = column![
            container(edition).padding(padding::left(3)),
            text("Minecraft").size(60).font(BOLD).color(Color::WHITE),
            container(details)
                .padding(padding::left(3))
                .style(|_| container::Style {
                    text_color: Some(color!(0xe4e4e7)),
                    ..Default::default()
                })
        ]
        .spacing(3);
        container(block)
            .width(Fill)
            .align_bottom(Fill)
            .padding([36, 40])
            .style(|_| {
                let fade = gradient::Linear::new(Degrees(90.))
                    .add_stop(0., BG.scale_alpha(0.75))
                    .add_stop(0.28, BG.scale_alpha(0.44))
                    .add_stop(0.63, BG.scale_alpha(0.));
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
        let refresh = button(icon(RELOAD, 17.))
            .padding(10)
            .style(control)
            .on_press_maybe((self.job.is_none() && !self.loading).then_some(Message::Reload));
        let search = row![
            field,
            container(hint(refresh, "Обновить каталог")).id(versions::REFRESH)
        ]
        .spacing(8)
        .align_y(Center);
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
                        .color(if selected { ACCENT } else { FG }),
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
                            style.background = Some(color!(0x34343a).into());
                        } else if focused {
                            style.background = Some(HOVER.into());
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
        let list = container(list).height(5. * versions::ROW);
        container(column![search, list].spacing(9))
            .padding(12)
            .width(314)
            .style(|_| container::Style {
                background: Some(PANEL.into()),
                border: border(LINE, 10.),
                ..Default::default()
            })
            .into()
    }

    pub(super) fn version_button(&self) -> Ui<'_> {
        let caption = column![
            label("Версия игры"),
            text(&self.prefs.version).size(16).font(MED)
        ]
        .spacing(2);
        let opened = self.picker.is_some();
        let body = row![
            icon(LAND, 34.),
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
            .width(214)
            .height(54)
            .padding([0, 12])
            .style(move |theme, status| {
                let mut style = control(theme, status);
                if opened {
                    style.border.color = ACCENT;
                }
                style
            })
            .into()
    }

    fn memory_button(&self) -> Ui<'static> {
        let details = column![
            label("Память"),
            text(format!("{} ГБ", self.memory.limit(&self.prefs)))
                .size(16)
                .font(MED)
                .color(FG)
        ]
        .spacing(3);
        button(row![icon(MEMORY, 18.), details].spacing(13).align_y(Center))
            .style(ghost)
            .padding([7, 12])
            .on_press_maybe(self.can_browse().then_some(Message::Go(Page::Settings)))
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
            icon(glyph, if busy { 16. } else { 19. }),
            text(title).size(if busy { 16 } else { 18 }).font(MED)
        ]
        .spacing(13)
        .align_y(Center);
        button(container(face).center(Fill))
            .width(190)
            .height(54)
            .style(if cancel { control } else { primary })
            .on_press_maybe(message)
            .into()
    }

    pub(super) fn home(&self) -> Ui<'_> {
        // A hidden launcher does not need the renderer's decoded panorama.
        let hidden =
            matches!(self.job, Some(Job::Starting | Job::Game)) && self.minimized.is_some();
        let art = (!hidden).then(|| {
            image(self.landscape.clone())
                .content_fit(ContentFit::Cover)
                .width(Fill)
                .height(Fill)
                .into()
        });
        // The tiny-skia renderer clips overlay layers to the banner's viewport.
        let hero = stack![space().width(Fill).height(Fill)]
            .extend(art)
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
        let mut controls = row![
            self.version_button(),
            space().width(18),
            self.memory_button(),
            space::horizontal()
        ]
        .align_y(Center);
        if self.loading && self.job.is_none() {
            controls =
                controls.push(container(label("Получаем данные…")).padding(padding::right(18)));
        }
        let bottom = container(controls.push(self.launch()))
            .width(Fill)
            .padding(padding::horizontal(EDGE).vertical(18));
        self.with_picker(column![hero, bottom].height(Fill).into())
    }

    pub(super) fn with_picker<'a>(&'a self, base: Ui<'a>) -> Ui<'a> {
        if let Some(picker) = &self.picker {
            let dismiss =
                mouse_area(space().width(Fill).height(Fill)).on_press(Message::DismissVersions);
            let menu = container(opaque(self.versions(picker)));
            let menu = if self.page == Page::Library {
                menu.align_top(Fill).padding(padding::left(EDGE).top(81))
            } else {
                menu.align_bottom(Fill)
                    .padding(padding::left(EDGE).bottom(79))
            };
            stack![base, opaque(dismiss), menu].into()
        } else {
            base
        }
    }
}
