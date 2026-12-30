//! The pause menu, for the keyboard and the mouse.

use quilha_engine::glam::{Vec2, Vec4};
use quilha_engine::render::{Lighting, OverlayItem, Place, Resolution, Upscaler, text_width};
use quilha_engine::{Action, Input};

const ITEMS: [&str; 6] = [
    "Continuar",
    "Volume",
    "Luz",
    "Resolução",
    "Ampliação",
    "Sair",
];
const CONTINUE: usize = 0;
const VOLUME: usize = 1;
const LIGHT: usize = 2;
const RESOLUTION: usize = 3;
const UPSCALER: usize = 4;
const QUIT: usize = 5;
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
    Quit,
    /// How many marks are on.
    Volume(u32),
    Lighting(Lighting),
    Resolution(Resolution),
    Upscaler(Upscaler),
}

pub struct Menu {
    selected: usize,
    volume: u32,
    lighting: Lighting,
    can_trace: bool,
    resolution: Resolution,
    upscaler: Upscaler,
    has_dlss: bool,
    cursor: Option<Vec2>,
}

impl Menu {
    pub fn new(volume: f32) -> Self {
        Self {
            selected: 0,
            volume: (volume * MARKS as f32).round() as u32,
            lighting: Lighting::default(),
            can_trace: true,
            resolution: Resolution::default(),
            upscaler: Upscaler::default(),
            has_dlss: true,
            cursor: None,
        }
    }

    /// How many marks are on.
    #[cfg(test)]
    pub fn volume(&self) -> u32 {
        self.volume
    }

    /// What lights the game now, which may have been chosen outside of it.
    pub fn show_lighting(&mut self, lighting: Lighting, can_trace: bool) {
        self.lighting = lighting;
        self.can_trace = can_trace;
    }

    /// How many pixels are drawn now, which may have been chosen outside too.
    pub fn show_resolution(&mut self, resolution: Resolution) {
        self.resolution = resolution;
    }

    /// Who finds the other pixels now, by the same rules.
    pub fn show_upscaler(&mut self, upscaler: Upscaler, has_dlss: bool) {
        self.upscaler = upscaler;
        self.has_dlss = has_dlss;
    }

    pub fn open(&mut self) {
        self.selected = 0;
        self.cursor = None;
    }

    /// The rules of the menu while it is open.
    pub fn step(&mut self, input: &Input) -> Option<Choice> {
        if input.pressed(Action::Pause) {
            return Some(Choice::Resume);
        }
        let count = ITEMS.len();
        if input.pressed(Action::Forward) {
            self.selected = (self.selected + count - 1) % count;
        }
        if input.pressed(Action::Back) {
            self.selected = (self.selected + 1) % count;
        }
        let under = input.cursor().and_then(row_at);
        // Only when it moves, or it would not let the keys choose. Where it is
        // when the menu opens is not a movement.
        if self.cursor.is_some()
            && input.cursor() != self.cursor
            && let Some(row) = under
        {
            self.selected = row;
        }
        self.cursor = input.cursor();

        if self.selected == VOLUME {
            if input.pressed(Action::Left) {
                return self.set_volume(self.volume.saturating_sub(1));
            }
            if input.pressed(Action::Right) {
                return self.set_volume(self.volume + 1);
            }
        }
        if self.selected == LIGHT && (input.pressed(Action::Left) || input.pressed(Action::Right)) {
            return Some(self.switch_lighting());
        }
        if self.selected == UPSCALER
            && (input.pressed(Action::Left) || input.pressed(Action::Right))
        {
            return Some(self.switch_upscaler());
        }
        if self.selected == RESOLUTION {
            if input.pressed(Action::Left) {
                return Some(self.turn_resolution(Resolution::ALL.len() - 1));
            }
            if input.pressed(Action::Right) {
                return Some(self.turn_resolution(1));
            }
        }
        let clicked = input.pressed(Action::Click).then_some(under).flatten();
        if let (Some(VOLUME), Some(cursor)) = (clicked, input.cursor()) {
            self.selected = VOLUME;
            return self.set_volume(marks_at(cursor.x));
        }
        let confirmed = input.pressed(Action::Confirm).then_some(self.selected);
        match clicked.or(confirmed)? {
            CONTINUE => Some(Choice::Resume),
            LIGHT => {
                self.selected = LIGHT;
                Some(self.switch_lighting())
            }
            RESOLUTION => {
                self.selected = RESOLUTION;
                Some(self.turn_resolution(1))
            }
            UPSCALER => {
                self.selected = UPSCALER;
                Some(self.switch_upscaler())
            }
            QUIT => Some(Choice::Quit),
            _ => None,
        }
    }

    /// There are two, so any way of changing it goes to the other. Also without
    /// rays: what a script does must not depend on the GPU.
    fn switch_lighting(&mut self) -> Choice {
        self.lighting = match self.lighting {
            Lighting::Baked => Lighting::Traced,
            Lighting::Traced => Lighting::Baked,
        };
        Choice::Lighting(self.lighting)
    }

    /// By the rules of the light.
    fn switch_upscaler(&mut self) -> Choice {
        self.upscaler = match self.upscaler {
            Upscaler::Own => Upscaler::Dlss,
            Upscaler::Dlss => Upscaler::Own,
        };
        Choice::Upscaler(self.upscaler)
    }

    fn upscaler_name(&self) -> &'static str {
        match (self.upscaler, self.has_dlss) {
            (Upscaler::Own, _) => "Quilha",
            (Upscaler::Dlss, true) => "NVIDIA DLSS",
            (Upscaler::Dlss, false) => "DLSS (sem suporte)",
        }
    }

    /// Goes so many ahead in the list, which starts again after its end.
    fn turn_resolution(&mut self, by: usize) -> Choice {
        let all = Resolution::ALL;
        let now = all.iter().position(|&one| one == self.resolution);
        self.resolution = all[(now.unwrap_or(0) + by) % all.len()];
        Choice::Resolution(self.resolution)
    }

    fn resolution_name(&self) -> &'static str {
        match self.resolution {
            Resolution::Native => "Nativa",
            Resolution::Quality => "Qualidade",
            Resolution::Balanced => "Equilíbrio",
            Resolution::Performance => "Desempenho",
        }
    }

    fn lighting_name(&self) -> &'static str {
        match (self.lighting, self.can_trace) {
            (Lighting::Baked, _) => "Pré-calculada",
            (Lighting::Traced, true) => "Raios",
            (Lighting::Traced, false) => "Raios (sem suporte)",
        }
    }

    fn set_volume(&mut self, volume: u32) -> Option<Choice> {
        let volume = volume.min(MARKS);
        let changed = volume != self.volume;
        self.volume = volume;
        changed.then_some(Choice::Volume(volume))
    }

    pub fn draw(&self, items: &mut Vec<OverlayItem>) {
        let mut shape = |at: Vec2, size: Vec2, radius: f32, color: Vec4| {
            items.push(OverlayItem::Box {
                place: center(at),
                size,
                radius,
                color,
            });
        };
        // Larger than any picture.
        shape(
            Vec2::ZERO,
            Vec2::splat(20_000.0),
            0.0,
            Vec4::new(0.0, 0.0, 0.0, 0.8),
        );
        let row = Vec2::new(0.0, row_y(self.selected));
        shape(row, ROW, 8.0, Vec4::new(1.0, 0.72, 0.38, 0.09));
        for mark in 0..MARKS {
            let alpha = if mark < self.volume { 0.95 } else { 0.2 };
            let at = Vec2::new(marks_start() + MARK_STEP * mark as f32, row_y(VOLUME));
            shape(at, MARK, 2.0, Vec4::new(1.0, 0.86, 0.66, alpha));
        }

        let mut text = |text: &str, at: Vec2, size: f32, alpha: f32| {
            items.push(OverlayItem::Text {
                place: center(at),
                size,
                color: Vec4::new(1.0, 1.0, 1.0, alpha),
                text: text.to_owned(),
            });
        };
        text("Pausado", Vec2::new(0.0, TITLE_Y), 52.0, 1.0);
        for (index, name) in ITEMS.into_iter().enumerate() {
            let value = match index {
                LIGHT => Some(self.lighting_name()),
                RESOLUTION => Some(self.resolution_name()),
                UPSCALER => Some(self.upscaler_name()),
                _ => None,
            };
            // The word goes to the left of what it is set to, both centered.
            let width = match value {
                Some(value) => text_width(name, TEXT) + GAP + text_width(value, TEXT),
                None if index == VOLUME => volume_width(),
                None => text_width(name, TEXT),
            };
            let x = (text_width(name, TEXT) - width) / 2.0;
            let alpha = if index == self.selected { 1.0 } else { 0.7 };
            text(name, Vec2::new(x, row_y(index)), TEXT, alpha);
            if let Some(value) = value {
                let x = (width - text_width(value, TEXT)) / 2.0;
                text(value, Vec2::new(x, row_y(index)), TEXT, alpha);
            }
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

fn row_at(cursor: Vec2) -> Option<usize> {
    (0..ITEMS.len()).find(|&row| {
        let from = (cursor - Vec2::new(0.0, row_y(row))).abs();
        from.x <= ROW.x / 2.0 && from.y <= ROW.y / 2.0
    })
}

/// The word, the marks and what is between them.
fn volume_width() -> f32 {
    text_width(ITEMS[VOLUME], TEXT) + GAP + MARK_STEP * (MARKS - 1) as f32 + MARK.x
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
        assert_eq!(press(&mut menu, Action::Left), None);
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Right), None);
        assert_eq!(press(&mut menu, Action::Left), Some(Choice::Volume(9)));
        assert_eq!(press(&mut menu, Action::Confirm), None);
        press(&mut menu, Action::Back);
        let traced = Some(Choice::Lighting(Lighting::Traced));
        let baked = Some(Choice::Lighting(Lighting::Baked));
        assert_eq!(press(&mut menu, Action::Right), traced);
        assert_eq!(press(&mut menu, Action::Right), baked);
        assert_eq!(press(&mut menu, Action::Left), traced);
        assert_eq!(press(&mut menu, Action::Confirm), baked);
        press(&mut menu, Action::Back);
        let drawn = |resolution| Some(Choice::Resolution(resolution));
        assert_eq!(press(&mut menu, Action::Right), drawn(Resolution::Quality));
        assert_eq!(press(&mut menu, Action::Left), drawn(Resolution::Native));
        assert_eq!(
            press(&mut menu, Action::Left),
            drawn(Resolution::Performance)
        );
        assert_eq!(press(&mut menu, Action::Confirm), drawn(Resolution::Native));
        press(&mut menu, Action::Back);
        let dlss = Some(Choice::Upscaler(Upscaler::Dlss));
        let own = Some(Choice::Upscaler(Upscaler::Own));
        assert_eq!(press(&mut menu, Action::Right), dlss);
        assert_eq!(press(&mut menu, Action::Left), own);
        assert_eq!(press(&mut menu, Action::Confirm), dlss);
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Quit));
        press(&mut menu, Action::Back);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Resume));
        press(&mut menu, Action::Forward);
        assert_eq!(press(&mut menu, Action::Confirm), Some(Choice::Quit));
        assert_eq!(press(&mut menu, Action::Pause), Some(Choice::Resume));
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
        assert_eq!(
            menu.step(&click(place_of("Continuar"))),
            Some(Choice::Resume)
        );
        assert_eq!(menu.step(&click(place_of("Sair"))), Some(Choice::Quit));
        for name in ["Luz", "Pré-calculada"] {
            menu.show_lighting(Lighting::Baked, true);
            let traced = Some(Choice::Lighting(Lighting::Traced));
            assert_eq!(menu.step(&click(place_of(name))), traced, "{name}");
        }
        for name in ["Resolução", "Nativa"] {
            menu.show_resolution(Resolution::Native);
            let fewer = Some(Choice::Resolution(Resolution::Quality));
            assert_eq!(menu.step(&click(place_of(name))), fewer, "{name}");
        }
        for name in ["Ampliação", "Quilha"] {
            menu.show_upscaler(Upscaler::Own, true);
            let dlss = Some(Choice::Upscaler(Upscaler::Dlss));
            assert_eq!(menu.step(&click(place_of(name))), dlss, "{name}");
        }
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

    #[test]
    fn a_cursor_at_rest_lets_the_keys_choose() {
        let mut menu = Menu::new(1.0);
        let over = |row| Input::default().with_cursor(Vec2::new(0.0, row_y(row)));
        let over_quit = over(QUIT);
        // Where it already was when the menu opened.
        for _ in 0..2 {
            menu.open();
            menu.step(&over_quit);
            assert_eq!(menu.selected, 0);
            let enter = over_quit.clone().with_pressed(Action::Confirm);
            assert_eq!(menu.step(&enter), Some(Choice::Resume));
        }
        menu.step(&over(0));
        menu.step(&over_quit);
        assert_eq!(menu.selected, QUIT);
        menu.step(&over_quit.clone().with_pressed(Action::Forward));
        menu.step(&over_quit);
        assert_eq!(menu.selected, UPSCALER);
    }

    #[test]
    fn what_is_chosen_is_told_and_fits() {
        let mut menu = Menu::new(1.0);
        let shown = |menu: &Menu, name: &str| {
            let mut items = Vec::new();
            menu.draw(&mut items);
            let texts = items.into_iter().filter_map(|item| match item {
                OverlayItem::Text {
                    text, place, size, ..
                } => Some((text, place, size)),
                _ => None,
            });
            let found: Vec<_> = texts.collect();
            let at = found.iter().position(|(text, ..)| text == name).unwrap();
            let (value, place, size) = found[at + 1].clone();
            // It fits in its row, after the word.
            let (_, word, _) = found[at];
            assert!(place.offset.x + text_width(&value, size) / 2.0 <= ROW.x / 2.0);
            assert!(word.offset.x - text_width(name, size) / 2.0 >= -ROW.x / 2.0);
            value
        };
        menu.show_lighting(Lighting::Baked, false);
        assert_eq!(shown(&menu, "Luz"), "Pré-calculada");
        menu.show_lighting(Lighting::Traced, true);
        assert_eq!(shown(&menu, "Luz"), "Raios");
        menu.show_lighting(Lighting::Traced, false);
        assert_eq!(shown(&menu, "Luz"), "Raios (sem suporte)");
        menu.show_upscaler(Upscaler::Dlss, true);
        assert_eq!(shown(&menu, "Ampliação"), "NVIDIA DLSS");
        menu.show_upscaler(Upscaler::Dlss, false);
        assert_eq!(shown(&menu, "Ampliação"), "DLSS (sem suporte)");
        let names = Resolution::ALL.map(|resolution| {
            menu.show_resolution(resolution);
            shown(&menu, "Resolução")
        });
        assert_eq!(names, ["Nativa", "Qualidade", "Equilíbrio", "Desempenho"]);
    }
}
