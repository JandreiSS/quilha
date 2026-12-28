//! The pause menu and the end screen, for the keyboard and the mouse.

use quilha_engine::glam::{Vec2, Vec4};
use quilha_engine::render::{OverlayItem, Place, text_width};
use quilha_engine::{Action, Input};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Continue,
    Restart,
    Volume,
    Quit,
}

impl Item {
    fn name(self) -> &'static str {
        match self {
            Self::Continue => "Continuar",
            Self::Restart => "Recomeçar",
            Self::Volume => "Volume",
            Self::Quit => "Sair",
        }
    }
}

const PAUSE: [Item; 4] = [Item::Continue, Item::Restart, Item::Volume, Item::Quit];
const END: [Item; 2] = [Item::Restart, Item::Quit];
/// The volume has as many marks.
pub const MARKS: u32 = 10;

// In points, from the center of the picture.
const TITLE_Y: f32 = -130.0;
const FIRST_Y: f32 = -40.0;
const ROW: Vec2 = Vec2::new(380.0, 52.0);
/// From one row to the next.
const ROW_STEP: f32 = 60.0;
const TEXT: f32 = 28.0;
const MARK: Vec2 = Vec2::new(10.0, 22.0);
const MARK_STEP: f32 = 17.0;
/// Between the word and what it is set to.
const GAP: f32 = 22.0;

/// What the game does about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Resume,
    Restart,
    Quit,
    /// How many marks are on.
    Volume(u32),
}

pub struct Menu {
    /// The level was crossed: there is nothing to continue.
    ended: bool,
    selected: usize,
    volume: u32,
    cursor: Option<Vec2>,
}

impl Menu {
    pub fn new(volume: f32) -> Self {
        Self {
            ended: false,
            selected: 0,
            volume: (volume * MARKS as f32).round() as u32,
            cursor: None,
        }
    }

    /// As a pause.
    pub fn open(&mut self) {
        (self.ended, self.selected, self.cursor) = (false, 0, None);
    }

    /// As the end of the level.
    pub fn finish(&mut self) {
        (self.ended, self.selected, self.cursor) = (true, 0, None);
    }

    fn items(&self) -> &'static [Item] {
        if self.ended { &END } else { &PAUSE }
    }

    fn row_at(&self, cursor: Vec2) -> Option<usize> {
        (0..self.items().len()).find(|&row| {
            let from = (cursor - Vec2::new(0.0, row_y(row))).abs();
            from.x <= ROW.x / 2.0 && from.y <= ROW.y / 2.0
        })
    }

    /// The rules of the menu while it is open.
    pub fn step(&mut self, input: &Input) -> Option<Choice> {
        if input.pressed(Action::Pause) && !self.ended {
            return Some(Choice::Resume);
        }
        let items = self.items();
        let count = items.len();
        if input.pressed(Action::Forward) {
            self.selected = (self.selected + count - 1) % count;
        }
        if input.pressed(Action::Back) {
            self.selected = (self.selected + 1) % count;
        }
        let under = input.cursor().and_then(|cursor| self.row_at(cursor));
        // Only when it moves, or it would not let the keys choose. Where it is
        // when the menu opens is not a movement.
        if self.cursor.is_some()
            && input.cursor() != self.cursor
            && let Some(row) = under
        {
            self.selected = row;
        }
        self.cursor = input.cursor();

        if items[self.selected] == Item::Volume {
            if input.pressed(Action::Left) {
                return self.set_volume(self.volume.saturating_sub(1));
            }
            if input.pressed(Action::Right) {
                return self.set_volume(self.volume + 1);
            }
        }
        let clicked = input.pressed(Action::Click).then_some(under).flatten();
        if let (Some(row), Some(cursor)) = (clicked, input.cursor())
            && items[row] == Item::Volume
        {
            self.selected = row;
            return self.set_volume(marks_at(cursor.x));
        }
        let confirmed = input.pressed(Action::Confirm).then_some(self.selected);
        match items[clicked.or(confirmed)?] {
            Item::Continue => Some(Choice::Resume),
            Item::Restart => Some(Choice::Restart),
            Item::Quit => Some(Choice::Quit),
            Item::Volume => None,
        }
    }

    fn set_volume(&mut self, volume: u32) -> Option<Choice> {
        let volume = volume.min(MARKS);
        let changed = volume != self.volume;
        self.volume = volume;
        changed.then_some(Choice::Volume(volume))
    }

    pub fn draw(&self, items: &mut Vec<OverlayItem>) {
        let rows = self.items();
        let volume_row = rows.iter().position(|&item| item == Item::Volume);
        let mut shape = |at: Vec2, size: Vec2, radius: f32, color: Vec4| {
            items.push(OverlayItem::Box {
                place: center(at),
                size,
                radius,
                color,
            });
        };
        // Larger than any picture. The end lets the grove be seen.
        let shade = if self.ended { 0.55 } else { 0.8 };
        shape(
            Vec2::ZERO,
            Vec2::splat(20_000.0),
            0.0,
            Vec4::new(0.0, 0.0, 0.0, shade),
        );
        let row = Vec2::new(0.0, row_y(self.selected));
        shape(row, ROW, 8.0, Vec4::new(1.0, 0.72, 0.38, 0.16));
        if let Some(volume_row) = volume_row {
            for mark in 0..MARKS {
                let alpha = if mark < self.volume { 0.95 } else { 0.2 };
                let at = Vec2::new(marks_start() + MARK_STEP * mark as f32, row_y(volume_row));
                shape(at, MARK, 2.0, Vec4::new(1.0, 0.86, 0.66, alpha));
            }
        }

        let mut text = |text: &str, at: Vec2, size: f32, alpha: f32| {
            items.push(OverlayItem::Text {
                place: center(at),
                size,
                color: Vec4::new(1.0, 1.0, 1.0, alpha),
                text: text.to_owned(),
            });
        };
        let title = if self.ended {
            "O portal se abriu"
        } else {
            "Pausado"
        };
        text(title, Vec2::new(0.0, TITLE_Y), 52.0, 1.0);
        for (index, item) in rows.iter().enumerate() {
            let name = item.name();
            // The word goes to the left of the marks, both centered.
            let width = match item {
                Item::Volume => volume_width(),
                _ => text_width(name, TEXT),
            };
            let x = (text_width(name, TEXT) - width) / 2.0;
            let alpha = if index == self.selected { 1.0 } else { 0.7 };
            text(name, Vec2::new(x, row_y(index)), TEXT, alpha);
        }
    }
}

fn center(offset: Vec2) -> Place {
    Place {
        anchor: Vec2::splat(0.5),
        offset,
    }
}

fn row_y(row: usize) -> f32 {
    FIRST_Y + ROW_STEP * row as f32
}

/// The word, the marks and what is between them.
fn volume_width() -> f32 {
    text_width(Item::Volume.name(), TEXT) + GAP + MARK_STEP * (MARKS - 1) as f32 + MARK.x
}

/// The center of the first mark.
fn marks_start() -> f32 {
    volume_width() / 2.0 - MARK_STEP * (MARKS - 1) as f32 - MARK.x / 2.0
}

/// How many marks a click at `x` turns on. Left of them, none.
fn marks_at(x: f32) -> u32 {
    let mark = ((x - marks_start()) / MARK_STEP + 0.5).floor() + 1.0;
    mark.clamp(0.0, MARKS as f32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(menu: &mut Menu, action: Action) -> Option<Choice> {
        menu.step(&Input::default().with_pressed(action))
    }

    #[test]
    fn the_keys_choose_and_change_the_volume() {
        let mut menu = Menu::new(1.0);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Resume));
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Restart));
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Right), None);
        assert_eq!(press(&mut menu, Action::Left), Some(Choice::Volume(9)));
        assert_eq!(press(&mut menu, Action::Confirm), None);
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Quit));
        assert_eq!(press(&mut menu, Action::Pause), Some(Choice::Resume));
    }

    #[test]
    fn the_end_offers_to_play_again_or_leave() {
        let mut menu = Menu::new(1.0);
        menu.finish();
        assert_eq!(press(&mut menu, Action::Pause), None);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Restart));
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Quit));
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Restart));
        menu.open();
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Resume));
    }

    #[test]
    fn the_mouse_chooses_where_things_are_drawn() {
        let mut menu = Menu::new(0.5);
        let mut items = Vec::new();
        menu.draw(&mut items);
        let place_of = |name: &str| {
            let found = items.iter().find_map(|item| match item {
                OverlayItem::Text { place, text, .. } if text == name => Some(place.offset),
                _ => None,
            });
            found.expect("it is drawn")
        };
        let click = |at| Input::default().with_cursor(at).with_pressed(Action::Click);
        assert_eq!(menu.step(&click(place_of("Pausado"))), None);
        let resume = menu.step(&click(place_of("Continuar")));
        assert_eq!(resume, Some(Choice::Resume));
        let restart = menu.step(&click(place_of("Recomeçar")));
        assert_eq!(restart, Some(Choice::Restart));
        assert_eq!(menu.step(&click(place_of("Sair"))), Some(Choice::Quit));
        assert_eq!(
            menu.step(&click(place_of("Volume"))),
            Some(Choice::Volume(0))
        );
        let marks: Vec<Vec2> = items
            .iter()
            .filter_map(|item| match item {
                OverlayItem::Box { place, size, .. } if *size == MARK => Some(place.offset),
                _ => None,
            })
            .collect();
        assert_eq!(marks.len(), MARKS as usize);
        for (index, at) in marks.into_iter().enumerate() {
            let on = Choice::Volume(index as u32 + 1);
            assert_eq!(menu.step(&click(at)), Some(on));
        }
    }
}
