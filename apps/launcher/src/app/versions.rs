use super::{Message, Release};
use iced::keyboard::{Event, Key, key::Named};
use iced::widget::operation;
use iced::{Subscription, Task};

pub(super) const SEARCH: &str = "version-search";
pub(super) const REFRESH: &str = "version-refresh";
pub(super) const LIST: &str = "version-list";
pub(super) const ROW: f32 = 38.;

#[derive(Default)]
pub(super) struct Picker {
    pub query: String,
    pub cursor: usize,
}

impl Picker {
    pub fn matches<'a>(&self, releases: &'a [Release], selected: &str) -> Vec<&'a Release> {
        let query = self.query.trim();
        let mut results: Vec<_> = releases.iter().filter(|r| r.id.contains(query)).collect();
        // Pin the current release until typing starts. An exact match wins over a newer patch.
        let first = if query.is_empty() { selected } else { query };
        results.sort_by_key(|r| (r.id != first, !r.id.starts_with(query)));
        results
    }

    pub fn filter(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.cursor = 0;
        operation::snap_to(LIST, operation::RelativeOffset::START)
    }

    pub fn move_by(&mut self, step: isize, releases: &[Release]) -> Task<Message> {
        let count = releases
            .iter()
            .filter(|r| r.id.contains(self.query.trim()))
            .count();
        self.cursor = self
            .cursor
            .saturating_add_signed(step)
            .min(count.saturating_sub(1));
        operation::scroll_to(
            LIST,
            operation::AbsoluteOffset {
                x: 0.,
                y: self.cursor.saturating_sub(2) as f32 * ROW,
            },
        )
    }
}

pub(super) fn keys() -> Subscription<Message> {
    iced::event::listen_with(|event, _, _| match event {
        iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Named(key),
            ..
        }) => match key {
            Named::ArrowDown => Some(Message::MoveVersion(1)),
            Named::ArrowUp => Some(Message::MoveVersion(-1)),
            Named::Escape => Some(Message::DismissVersions),
            _ => None,
        },
        _ => None,
    })
}
