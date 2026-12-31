//! Fields that tell apart what is being typed or dragged from what is decided.

use egui::text::{CCursor, CCursorRange};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::text_edit::TextEditState;
use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Key, Mesh, Popup, PopupCloseBehavior, Rect, Response,
    Role, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, pos2, vec2,
};

use super::Pass;
use super::icons::{self, Icon};
use super::theme;
use crate::state::{Edit, TextPlace};
use crate::texts::{label, note};

/// What happened to a field in this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Change<T> {
    /// Not decided yet: it may still be dropped.
    Show(T),
    /// What was shown stays.
    Keep,
    /// What was shown never happened.
    Drop,
}

/// A number to drag or to type. What is typed is kept as it is, even out of
/// `limits`, so that whoever checks it can tell why it is refused.
pub struct Number {
    pub id: Id,
    pub value: f32,
    pub limits: [Option<f32>; 2],
    /// At the left, as X, Y and Z have.
    pub letter: Option<(&'static str, Color32)>,
    /// Drawn after the value when it is not being typed and there is room.
    pub unit: &'static str,
    pub wrong: bool,
    /// Only whole numbers fit, and a drag goes by them.
    pub whole: bool,
}

/// With less than this, the letter of a number gives its place to the digits, and
/// only its color stays.
const NARROW: f32 = 64.0;

impl Number {
    pub fn show(self, ui: &mut Ui, width: f32) -> (Response, Vec<Change<f32>>) {
        let id = self.id;
        let mut changes = Vec::new();
        let (_, rect) = ui.allocate_space(theme::field(width));
        let editing = has_focus(ui, id);
        let started = ui.memory(|memory| !memory.had_focus_last_frame(id));
        let typed: Option<String> = ui.data_mut(|data| data.remove_temp(id));

        let response = if editing {
            let last = id.with("last");
            let known = ui.data(|data| data.get_temp::<f32>(last));
            // Someone else may change it, and then it is not what was typed.
            let changed = known.is_some_and(|known| known != self.value)
                && typed.as_deref().and_then(parse) != Some(self.value);
            let fresh = typed.is_none() || started || changed;
            let mut text = typed.filter(|_| !fresh);
            let text = text.get_or_insert_with(|| self.value.to_string());
            if fresh {
                select_all(ui, id, text);
            }
            ui.data_mut(|data| data.insert_temp(last, self.value));
            let margin = egui::Margin {
                left: self.start(width) as i8,
                right: 4,
                top: 4,
                bottom: 4,
            };
            let edit = field(text, id).margin(margin).desired_width(width);
            let response = ui.put(rect, edit);
            outline(ui, rect, theme::ACCENT);
            let number = parse(text);
            if response.changed() {
                changes.extend(number.map(Change::Show));
            }
            if response.lost_focus() {
                // Half of a number is not one.
                changes.push(number.map_or(Change::Drop, |_| Change::Keep));
            } else {
                let text = text.clone();
                ui.data_mut(|data| data.insert_temp(id, text));
            }
            if number.is_none() {
                outline(ui, rect, theme::ERROR);
            }
            response
        } else {
            if let Some(text) = typed {
                // The focus went away between two frames.
                let dropped = ui.input(|input| input.key_pressed(Key::Escape));
                changes.push(match parse(&text) {
                    Some(_) if !dropped => Change::Keep,
                    _ => Change::Drop,
                });
            }
            let response = ui.interact(rect, id, Sense::click_and_drag());
            self.pull(ui, &response, &mut changes);
            self.paint(ui, rect, &response);
            if response.clicked() {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            response.on_hover_cursor(CursorIcon::ResizeHorizontal)
        };
        if let Some((_, color)) = self.letter
            && width < NARROW
        {
            let line = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
            let corner = egui::CornerRadius {
                nw: 5,
                sw: 5,
                ..Default::default()
            };
            ui.painter().rect_filled(line, corner, color);
        } else if let Some((letter, color)) = self.letter {
            let at = pos2(rect.left() + 11.0, rect.center().y);
            let font = theme::strong(theme::SMALL);
            let painter = ui.painter();
            painter.text(at, Align2::CENTER_CENTER, letter, font, color);
        }
        if self.wrong {
            outline(ui, rect, theme::ERROR);
        }
        (response, changes)
    }

    /// Dragging sideways, slower with Shift.
    fn pull(&self, ui: &Ui, response: &Response, changes: &mut Vec<Change<f32>>) {
        // The value before rounding, which only exists during a drag.
        let exact = self.id.with("exact");
        if response.drag_started() {
            ui.data_mut(|data| data.insert_temp(exact, f64::from(self.value)));
        }
        let Some(value) = ui.data(|data| data.get_temp::<f64>(exact)) else {
            return;
        };
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            ui.data_mut(|data| data.remove_temp::<f64>(exact));
            changes.push(Change::Drop);
            return;
        }
        let slow = ui.input(|input| input.modifiers.shift);
        let step = self.step() * if slow { 0.1 } else { 1.0 };
        let shown = if self.whole { 1.0 } else { step };
        let moved = f64::from(response.drag_delta().x);
        if moved != 0.0 {
            let [low, high] = self.limits.map(|limit| limit.map(f64::from));
            let value = (value + moved * step)
                .max(low.unwrap_or(f64::MIN))
                .min(high.unwrap_or(f64::MAX));
            ui.data_mut(|data| data.insert_temp(exact, value));
            changes.push(Change::Show(round(value, shown)));
        }
        if response.drag_stopped() {
            ui.data_mut(|data| data.remove_temp::<f64>(exact));
            changes.push(Change::Keep);
        }
    }

    /// How much a point of the mouse is worth, as a decimal that is short.
    fn step(&self) -> f64 {
        if self.whole {
            return 0.1;
        }
        if let [Some(low), Some(high)] = self.limits
            && high - low <= 2.0
        {
            return if high - low <= 0.5 { 0.001 } else { 0.005 };
        }
        match self.value.abs() {
            value if value >= 1000.0 => 10.0,
            value if value >= 100.0 => 1.0,
            value if value >= 10.0 => 0.1,
            _ => 0.01,
        }
    }

    /// Where the value starts.
    fn start(&self, width: f32) -> f32 {
        if self.letter.is_some() && width >= NARROW {
            21.0
        } else {
            8.0
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, response: &Response) {
        let hot = response.hovered() || response.dragged();
        let fill = if hot { theme::BUTTON } else { theme::DEEP };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let font = theme::font(theme::BODY);
        let color = ui.visuals().text_color();
        let left = rect.left() + self.start(rect.width());
        let value = painter.layout_no_wrap(shown(self.value), font.clone(), color);
        let at = pos2(left, rect.center().y - value.size().y / 2.0);
        let unit = painter.layout_no_wrap(self.unit.to_owned(), font, theme::WEAK);
        let end = pos2(left + value.size().x, at.y);
        painter.galley(at, value, color);
        if end.x + unit.size().x <= rect.right() - 3.0 {
            painter.galley(end, unit, theme::WEAK);
        }
    }
}

/// A line to drag between the limits of a number. `mark` is the one of the number.
pub fn slider(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    id: Id,
    value: f32,
    [low, high]: [f32; 2],
    width: f32,
) -> Vec<Change<f32>> {
    const KNOB: f32 = 6.0;
    // Tab goes to the number, which is the same value.
    let sense = Sense::CLICK | Sense::DRAG;
    let (rect, response) = ui.allocate_exact_size(theme::field(width), sense);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    pass.mark(ui, &format!("{mark}/slider"), &response);
    let track = rect.shrink2(vec2(KNOB, 0.0));
    let mut changes = Vec::new();
    // After Esc the button is still down, and it may move on.
    let dropped = id.with("dropped");
    if ui.input(|input| input.pointer.any_pressed()) {
        ui.data_mut(|data| data.remove_temp::<bool>(dropped));
    }
    // Esc ends a drag in this same frame.
    let held = response.is_pointer_button_down_on() || response.drag_stopped();
    if held && ui.input(|input| input.key_pressed(Key::Escape)) {
        ui.data_mut(|data| data.insert_temp(dropped, true));
        changes.push(Change::Drop);
    }
    let dropped = ui.data(|data| data.get_temp::<bool>(dropped)).is_some();
    if (response.is_pointer_button_down_on() || response.clicked())
        && !dropped
        && let Some(at) = response.interact_pointer_pos()
    {
        let part = ((at.x - track.left()) / track.width()).clamp(0.0, 1.0);
        let step = match high - low {
            range if range <= 0.5 => 0.001,
            range if range <= 2.0 => 0.01,
            range if range <= 40.0 => 0.1,
            _ => 1.0,
        };
        let new = round(f64::from(low + part * (high - low)), step).clamp(low, high);
        if new != value {
            changes.push(Change::Show(new));
        }
    }
    if (response.drag_stopped() || response.clicked()) && !dropped {
        changes.push(Change::Keep);
    }

    let part = ((value - low) / (high - low)).clamp(0.0, 1.0);
    let hot = response.hovered() || response.is_pointer_button_down_on();
    let line = |to: f32| {
        Rect::from_min_max(
            pos2(track.left() - 2.0, rect.center().y - 2.0),
            pos2(to, rect.center().y + 2.0),
        )
    };
    let at = track.left() + track.width() * part;
    let painter = ui.painter();
    painter.rect_filled(line(track.right() + 2.0), 2.0, theme::PRESSED);
    painter.rect_filled(line(at), 2.0, theme::ACCENT);
    let knob = if hot { theme::BRIGHT } else { theme::TEXT };
    let edge = Stroke::new(2.0, theme::RAISED);
    let at = pos2(at, rect.center().y);
    painter.circle(at, if hot { KNOB + 1.0 } else { KNOB }, knob, edge);
    changes
}

/// On or off.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(32.0, theme::ROW), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, ""));
    let body = Rect::from_center_size(rect.center(), vec2(32.0, 18.0));
    let hot = response.hovered();
    let fill = match (*on, hot) {
        (true, false) => theme::MAIN,
        (true, true) => theme::MAIN_HOVERED,
        (false, false) => theme::PRESSED,
        (false, true) => theme::FAINT,
    };
    let painter = ui.painter();
    painter.rect_filled(body, 9.0, fill);
    let x = if *on {
        body.right() - 9.0
    } else {
        body.left() + 9.0
    };
    painter.circle_filled(pos2(x, body.center().y), 6.5, theme::BRIGHT);
    focus_ring(ui, body, &response);
    response
}

pub fn focus_ring(ui: &Ui, rect: Rect, response: &Response) {
    if response.has_focus() {
        outline(ui, rect, theme::ACCENT);
    }
}

/// A button with only a sign on it.
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, enabled: bool, on: bool) -> Response {
    let button = |ui: &mut Ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(28.0, theme::ROW), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
        let fill = match (on, response.hovered(), response.is_pointer_button_down_on()) {
            (_, _, true) => theme::PRESSED,
            (true, false, _) => theme::SELECTED,
            (_, true, _) => theme::HOVERED,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        let color = match (on, response.hovered()) {
            (true, _) => theme::ACCENT,
            (false, true) => theme::BRIGHT,
            _ => theme::TEXT,
        };
        icons::paint(ui.painter(), icon, rect.center(), 16.0, color);
        focus_ring(ui, rect, &response);
        response
    };
    ui.add_enabled(enabled, button)
        .on_hover_text(tip)
        .on_disabled_hover_text(tip)
}

/// Like [`icon_button`], for what is on most of the time and is not the thing to
/// look at.
pub fn quiet_button(ui: &mut Ui, icon: Icon, tip: &str, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, theme::ROW), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, tip));
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, theme::HOVERED);
    }
    let color = if on { theme::TEXT } else { theme::FAINT };
    icons::paint(ui.painter(), icon, rect.center(), 16.0, color);
    focus_ring(ui, rect, &response);
    response.on_hover_text(tip)
}

/// The one thing to do next, or a quiet one with a sign.
pub fn wide_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
    main: bool,
    width: Option<f32>,
) -> Response {
    let button = |ui: &mut Ui| {
        let font = if main {
            theme::strong(theme::BODY)
        } else {
            theme::font(theme::BODY)
        };
        let text = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, theme::BRIGHT);
        let sign = if icon.is_some() { 22.0 } else { 0.0 };
        let content = text.size().x + sign;
        let width = width.unwrap_or(content + 24.0).max(content + 12.0);
        let (rect, response) = ui.allocate_exact_size(theme::field(width), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
        let fill = match (main, response.hovered()) {
            _ if response.is_pointer_button_down_on() => theme::PRESSED,
            (true, false) => theme::MAIN,
            (true, true) => theme::MAIN_HOVERED,
            (false, false) => theme::BUTTON,
            (false, true) => theme::HOVERED,
        };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        let color = if main || response.hovered() {
            theme::BRIGHT
        } else {
            theme::TEXT
        };
        let mut left = rect.center().x - content / 2.0;
        if let Some(icon) = icon {
            let at = pos2(left + 8.0, rect.center().y);
            icons::paint(ui.painter(), icon, at, 16.0, color);
            left += sign;
        }
        let at = pos2(left, rect.center().y - text.size().y / 2.0);
        ui.painter()
            .galley_with_override_text_color(at, text, color);
        focus_ring(ui, rect, &response);
        response
    };
    ui.add_enabled(enabled, button)
}

/// One of the names above a panel that shows one thing at a time.
pub fn tab(ui: &mut Ui, label: &str, on: bool) -> Response {
    let font = theme::strong(theme::TITLE);
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, theme::BRIGHT);
    let size = vec2(text.size().x + 16.0, theme::ROW);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, label));
    let color = if on || response.hovered() {
        theme::BRIGHT
    } else {
        theme::WEAK
    };
    let at = rect.center() - text.size() / 2.0;
    ui.painter()
        .galley_with_override_text_color(at, text, color);
    if on {
        let line = Rect::from_min_max(
            pos2(rect.left() + 8.0, rect.bottom() - 2.0),
            pos2(rect.right() - 8.0, rect.bottom()),
        );
        ui.painter().rect_filled(line, 1.0, theme::ACCENT);
    }
    focus_ring(ui, rect, &response);
    response
}

/// Choices side by side, of which there is always one. Returns another one.
pub fn choices<T: Copy + PartialEq>(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    options: &[(&str, &str, T)],
    now: T,
) -> Option<T> {
    let mut chosen = None;
    let font = theme::font(theme::SMALL);
    let texts: Vec<_> = options
        .iter()
        .map(|(_, label, _)| {
            let painter = ui.painter();
            painter.layout_no_wrap((*label).to_owned(), font.clone(), theme::TEXT)
        })
        .collect();
    let width: f32 = texts.iter().map(|text| text.size().x + 18.0).sum();
    let (_, whole) = ui.allocate_space(theme::field(width + 4.0));
    ui.painter().rect_filled(whole, theme::RADIUS, theme::DEEP);
    let mut left = whole.left() + 2.0;
    for ((mark, label, value), text) in options.iter().zip(texts) {
        let size = vec2(text.size().x + 18.0, whole.height() - 4.0);
        let rect = Rect::from_min_size(pos2(left, whole.top() + 2.0), size);
        left = rect.right();
        let response = ui.interact(rect, super::salted(&["choice", mark]), Sense::click());
        let on = *value == now;
        let kind = Role::Tab;
        response.widget_info(|| WidgetInfo::selected(kind, true, on, *label));
        pass.mark(ui, mark, &response);
        if on {
            ui.painter()
                .rect_filled(rect, theme::RADIUS, theme::PRESSED);
        }
        let color = if on || response.hovered() {
            theme::BRIGHT
        } else {
            theme::WEAK
        };
        let at = rect.center() - text.size() / 2.0;
        ui.painter()
            .galley_with_override_text_color(at, text, color);
        focus_ring(ui, rect, &response);
        if response.clicked() && !on {
            chosen = Some(*value);
        }
    }
    chosen
}

/// A line of a menu.
pub struct Item<'a> {
    pub icon: Option<(Icon, Color32)>,
    pub label: &'a str,
    /// The keys that do the same.
    pub keys: &'a str,
    pub enabled: bool,
    /// For what is on or off.
    pub on: Option<bool>,
    /// Opens another menu at the right.
    pub more: bool,
}

impl<'a> Item<'a> {
    pub fn new(icon: Icon, label: &'a str) -> Self {
        Self {
            icon: Some((icon, theme::WEAK)),
            label,
            keys: "",
            enabled: true,
            on: None,
            more: false,
        }
    }

    pub fn choice(label: &'a str, on: bool) -> Self {
        Self {
            on: Some(on),
            icon: None,
            ..Self::new(Icon::Check, label)
        }
    }

    pub fn show(self, ui: &mut Ui, pass: &mut Pass<'_>, mark: &str) -> Response {
        let enabled = self.enabled;
        let response = ui.add_enabled(enabled, |ui: &mut Ui| self.draw(ui));
        pass.mark(ui, mark, &response);
        response
    }

    fn draw(self, ui: &mut Ui) -> Response {
        let size = vec2(ui.available_width(), theme::ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let (enabled, label) = (self.enabled, self.label);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
        let hot = enabled && (response.hovered() || response.has_focus());
        if hot {
            ui.painter()
                .rect_filled(rect, theme::RADIUS, theme::HOVERED);
        }
        let middle = rect.center().y;
        let sign = pos2(rect.left() + 16.0, middle);
        match (self.on, self.icon) {
            (Some(true), _) => icons::paint(ui.painter(), Icon::Check, sign, 16.0, theme::ACCENT),
            (Some(false), _) => {}
            (_, Some((icon, color))) => {
                let bright = hot && color == theme::WEAK;
                let color = if bright { theme::BRIGHT } else { color };
                icons::paint(ui.painter(), icon, sign, 16.0, color);
            }
            _ => {}
        }
        let color = if hot { theme::BRIGHT } else { theme::TEXT };
        let mut right = rect.right() - 10.0;
        if self.more {
            let at = pos2(rect.right() - 12.0, middle);
            icons::paint(ui.painter(), Icon::Right, at, 16.0, theme::WEAK);
            right -= 14.0;
        }
        if !self.keys.is_empty() {
            let font = theme::font(theme::SMALL);
            let at = pos2(right, middle);
            let keys = ui
                .painter()
                .text(at, Align2::RIGHT_CENTER, self.keys, font, theme::WEAK);
            right = keys.left() - 12.0;
        }
        let place = Rect::from_min_max(
            pos2(rect.left() + 32.0, rect.top()),
            pos2(right, rect.bottom()),
        );
        line(ui, place, label, theme::font(theme::BODY), color);
        response
    }
}

/// One line of text at the left of `rect`, in the middle of its height and cut
/// where it ends. Returns where the text ended.
pub fn line(ui: &Ui, rect: Rect, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(rect.width().max(8.0));
    let galley = ui.painter().layout_job(job);
    let at = pos2(rect.left(), rect.center().y - galley.size().y / 2.0);
    let end = at.x + galley.size().x;
    ui.painter().galley(at, galley, color);
    end
}

/// A field to search with, which can be emptied by a click.
pub fn search(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    id: Id,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let (_, rect) = ui.allocate_space(theme::field(width));
    let margin = egui::Margin {
        left: 28,
        right: 26,
        top: 4,
        bottom: 4,
    };
    let edit = field(text, id).margin(margin).hint_text(hint);
    let response = ui.put(rect, edit.desired_width(width));
    pass.mark(ui, mark, &response);
    focus_ring(ui, rect, &response);
    let at = pos2(rect.left() + 15.0, rect.center().y);
    icons::paint(ui.painter(), Icon::Search, at, 16.0, theme::WEAK);
    if !text.is_empty() {
        let place =
            Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(20.0, 20.0));
        let clear = ui.interact(place, id.with("clear"), Sense::click());
        pass.mark(ui, &format!("{mark}/clear"), &clear);
        let color = if clear.hovered() {
            theme::BRIGHT
        } else {
            theme::WEAK
        };
        icons::paint(ui.painter(), Icon::Close, place.center(), 16.0, color);
        if clear.clicked() {
            text.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
    response
}

/// Like [`line`], for a folder: what is cut is its start, which says the least.
pub fn folder(ui: &Ui, rect: Rect, path: &str, font: FontId, color: Color32) {
    let fits = |text: &str| {
        let text = text.to_owned();
        let galley = ui.painter().layout_no_wrap(text, font.clone(), color);
        galley.size().x <= rect.width()
    };
    let mut shown = path.to_owned();
    let mut rest = path;
    while !fits(&shown)
        && let Some((_, end)) = rest.split_once('/')
    {
        rest = end;
        shown = format!("…/{end}");
    }
    line(ui, rect, &shown, font, color);
}

/// How many there are, in a pill.
pub fn count(ui: &mut Ui, number: usize, color: Color32) -> Response {
    let font = theme::strong(11.0);
    let text = ui.painter().layout_no_wrap(number.to_string(), font, color);
    let size = vec2((text.size().x + 10.0).max(18.0), 16.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, color.gamma_multiply(0.16));
    painter.galley(rect.center() - text.size() / 2.0, text, color);
    response
}

/// Nobody reads more than four decimals. All of them are there to edit.
pub fn shown(value: f32) -> String {
    let exact = value.to_string();
    match exact.split_once('.') {
        Some((_, decimals)) if decimals.len() > 4 => {
            let short = format!("{value:.4}");
            let short = short.trim_end_matches('0').trim_end_matches('.');
            match short {
                // Not nothing, only small.
                "0" | "-0" => format!("{value:e}"),
                _ => short.to_owned(),
            }
        }
        _ => exact,
    }
}

/// With a comma or a point, as people write.
pub fn parse(text: &str) -> Option<f32> {
    let text = text.trim().replace(',', ".");
    let value: f32 = text.parse().ok()?;
    // Adding zero turns -0 into 0.
    value.is_finite().then_some(value + 0.0)
}

pub fn round(value: f64, step: f64) -> f32 {
    // Dividing by a whole number gives the decimal that a person would write.
    let parts = step.recip().round().max(1.0);
    if step >= 1.0 {
        ((value / step).round() * step) as f32 + 0.0
    } else {
        ((value * parts).round() / parts) as f32 + 0.0
    }
}

/// A line of text of the scene. What is typed is kept in the editor, and decided
/// with Enter, Tab or a click elsewhere. `short` takes the place of the value while nobody is in the field.
pub fn text(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    id: Id,
    (entity, place): (&str, TextPlace),
    (value, short): (&str, Option<&str>),
    hint: &str,
    width: f32,
) -> Response {
    let (_, rect) = ui.allocate_space(theme::field(width));
    let (mut text, wrong) = typed(pass, entity, place, value);
    let editing = has_focus(ui, id);
    if let Some(short) = short.filter(|_| !editing && text == value) {
        // Only to be looked at, so nothing of it may be taken as typed.
        let mut short = short.to_owned();
        let edit = field(&mut short, id).desired_width(width).hint_text(hint);
        return ui.put(rect, edit);
    }
    let started = ui.memory(|memory| !memory.had_focus_last_frame(id));
    let seen: Option<String> = ui.data_mut(|data| data.remove_temp(id));
    // To type over it, also when someone else changed it.
    if editing && (started || seen.as_ref() != Some(&text)) {
        select_all(ui, id, &text);
    }
    let response = ui.put(
        rect,
        field(&mut text, id).desired_width(width).hint_text(hint),
    );
    focus_ring(ui, rect, &response);
    if wrong {
        outline(ui, rect, theme::ERROR);
    }
    if editing {
        ui.data_mut(|data| data.insert_temp(id, text.clone()));
    }
    follow(pass, &response, entity, place, text);
    response
}

/// What is typed in a place, or else its `value`, and whether it was refused.
pub fn typed(pass: &Pass<'_>, entity: &str, place: TextPlace, value: &str) -> (String, bool) {
    let typed = pass.editor.typed();
    let typed = typed.filter(|typed| typed.entity == entity && typed.place == place);
    match typed {
        Some(typed) => (typed.text.clone(), typed.problems.is_some()),
        None => (value.to_owned(), false),
    }
}

/// Gives the editor what is typed in a field, which was just drawn.
pub fn follow(
    pass: &mut Pass<'_>,
    response: &Response,
    entity: &str,
    place: TextPlace,
    text: String,
) {
    let typed = pass.editor.typed();
    let waiting = typed.is_some_and(|typed| typed.entity == entity && typed.place == place);
    if response.changed() || (waiting && response.has_focus()) {
        pass.text_field = Some(response.id);
    }
    if response.changed() {
        pass.edits.push(Edit::Type {
            entity: entity.to_owned(),
            place,
            text,
        });
    }
}

/// Like the numbers and texts that are not being typed.
pub fn field(text: &mut String, id: Id) -> TextEdit<'_> {
    TextEdit::singleline(text)
        .id(id)
        .margin(egui::Margin::symmetric(8, 4))
        .min_size(theme::field(0.0))
        .align(Align2::LEFT_CENTER)
}

/// Also makes Tab stop here.
fn has_focus(ui: &Ui, id: Id) -> bool {
    let layer = ui.layer_id();
    ui.is_enabled()
        && ui.memory_mut(|memory| {
            memory.interested_in_focus(id, layer);
            memory.has_focus(id)
        })
}

pub fn select_all(ui: &Ui, id: Id, text: &str) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), id);
}

fn outline(ui: &Ui, rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.0, color);
    let painter = ui.painter();
    painter.rect_stroke(rect, theme::RADIUS, stroke, StrokeKind::Inside);
}

/// A color in linear RGB, which may shine above 1. `name` is the one of its mark.
pub fn color(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    name: &str,
    id: Id,
    value: [f32; 3],
    limits: [Option<f32>; 2],
) -> Vec<Change<[f32; 3]>> {
    let language = pass.language;
    let (rect, swatch) = ui.allocate_exact_size(theme::field(34.0), Sense::click());
    ui.painter()
        .rect_filled(rect, theme::RADIUS, preview(value));
    let edge = if swatch.hovered() || swatch.has_focus() {
        theme::BRIGHT
    } else {
        theme::EDGE
    };
    outline(ui, rect, edge);
    let swatch = swatch.on_hover_text(note::COLOR.get(language));
    pass.mark(ui, &format!("{name}/swatch"), &swatch);

    let mut changes = Vec::new();
    Popup::from_toggle_button_response(&swatch)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::Frame::new().inner_margin(theme::S2).show(ui, |ui| {
                ui.set_width(PICKER.x);
                changes = pick_color(ui, pass, name, id, value, limits);
            });
        });
    changes
}

const PICKER: egui::Vec2 = vec2(268.0, 160.0);
/// To start from, as tint and gray.
const PRESETS: [[f32; 3]; 9] = [
    [1.0, 1.0, 1.0],
    [1.0, 0.76, 0.48],
    [0.62, 0.78, 1.0],
    [0.9, 0.05, 0.03],
    [1.0, 0.32, 0.02],
    [1.0, 0.75, 0.05],
    [0.08, 0.6, 0.12],
    [0.03, 0.55, 0.65],
    [0.06, 0.16, 0.9],
];

/// Hue across, saturation down, and apart from them how strong the light is: the
/// largest of the three numbers.
fn pick_color(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    name: &str,
    id: Id,
    value: [f32; 3],
    limits: [Option<f32>; 2],
) -> Vec<Change<[f32; 3]>> {
    let language = pass.language;
    let mut changes = Vec::new();
    let strength = value.into_iter().fold(0.0, f32::max);
    // Grays and black have no hue: it is where one left it.
    let tint_id = id.with("tint");
    let known = ui.data(|data| data.get_temp::<[f32; 2]>(tint_id));
    let [hue, saturation] = known
        .filter(|&tint| strength == 0.0 || close(tinted(tint, strength), value))
        .unwrap_or_else(|| tint_of(value));

    let (rect, area) = ui.allocate_exact_size(PICKER, Sense::click_and_drag());
    paint_tints(ui, rect);
    let at = rect.min + vec2(hue, saturation) * rect.size();
    // The corners of the area, which a mesh does not have.
    let corner = egui::epaint::RectShape::stroke(
        rect.expand(2.0),
        egui::CornerRadius::same(8),
        Stroke::new(4.0, theme::RAISED),
        StrokeKind::Middle,
    );
    ui.painter().add(corner);
    let ring = Stroke::new(3.0, Color32::from_black_alpha(140));
    ui.painter().circle_stroke(at, 8.0, ring);
    let ring = Stroke::new(2.0, Color32::WHITE);
    ui.painter().circle(at, 7.0, preview(value), ring);
    pass.mark(ui, &format!("{name}/picker"), &area);
    if (area.is_pointer_button_down_on() || area.clicked())
        && let Some(at) = area.interact_pointer_pos()
    {
        let at = ((at - rect.min) / rect.size()).clamp(egui::Vec2::ZERO, egui::Vec2::splat(1.0));
        let tint = [at.x, at.y];
        ui.data_mut(|data| data.insert_temp(tint_id, tint));
        // On black, a choice of color would show nothing.
        let strength = if strength == 0.0 { 1.0 } else { strength };
        changes.push(Change::Show(tinted(tint, strength)));
    }
    if area.drag_stopped() || area.clicked() {
        // Esc ends a drag too.
        let dropped = ui.input(|input| input.key_pressed(Key::Escape));
        changes.push(if dropped { Change::Drop } else { Change::Keep });
    }

    ui.add_space(theme::S1);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (index, preset) in PRESETS.into_iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            pass.mark(ui, &format!("{name}/preset/{index}"), &response);
            ui.painter()
                .rect_filled(rect.shrink(2.0), 5.0, preview(preset));
            if response.hovered() || response.has_focus() {
                outline(ui, rect, theme::BRIGHT);
            }
            if response.clicked() {
                let tint = tint_of(preset);
                ui.data_mut(|data| data.insert_temp(tint_id, tint));
                let strength = if strength == 0.0 { 1.0 } else { strength };
                changes.extend([Change::Show(tinted(tint, strength)), Change::Keep]);
            }
        }
    });
    ui.add_space(theme::S1);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label::STRENGTH.get(language)).color(theme::WEAK));
        let number = Number {
            id: id.with("strength"),
            value: strength,
            limits,
            letter: None,
            unit: "",
            wrong: false,
            whole: false,
        };
        let width = ui.available_width();
        let (response, typed) = number.show(ui, width);
        pass.mark(ui, &format!("{name}/strength"), &response);
        changes.extend(typed.into_iter().map(|change| match change {
            Change::Show(strength) => {
                ui.data_mut(|data| data.insert_temp(tint_id, [hue, saturation]));
                Change::Show(tinted([hue, saturation], strength))
            }
            Change::Keep => Change::Keep,
            Change::Drop => Change::Drop,
        }));
    });
    changes
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    let largest = b.into_iter().fold(0.0, f32::max);
    a.into_iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= 1e-3 * largest.max(1.0))
}

/// Rounded, so that the file has no numbers that nobody can read.
fn tinted([hue, saturation]: [f32; 2], strength: f32) -> [f32; 3] {
    let color = egui::ecolor::Hsva::new(hue, saturation_to_linear(saturation), 1.0, 1.0).to_rgb();
    color.map(|channel| round(f64::from(channel) * f64::from(strength), 1e-4))
}

fn tint_of(color: [f32; 3]) -> [f32; 2] {
    let hsva = egui::ecolor::Hsva::from_rgb(color.map(|channel| channel.max(0.0)));
    // How gray it is, as the eye sees it.
    let gray = egui::ecolor::gamma_from_linear(1.0 - hsva.s);
    [hsva.h, 1.0 - gray]
}

fn saturation_to_linear(saturation: f32) -> f32 {
    1.0 - egui::ecolor::linear_from_gamma(1.0 - saturation)
}

/// How a color looks: what shines above 1 keeps its hue.
pub fn preview(color: [f32; 3]) -> Color32 {
    let largest = color.into_iter().fold(1.0, f32::max);
    let [r, g, b] = color.map(|channel| channel.max(0.0) / largest);
    egui::Rgba::from_rgb(r, g, b).into()
}

fn paint_tints(ui: &Ui, rect: Rect) {
    const COLUMNS: u32 = 36;
    const ROWS: u32 = 12;
    let mut mesh = Mesh::default();
    for row in 0..=ROWS {
        for column in 0..=COLUMNS {
            let at = vec2(column as f32 / COLUMNS as f32, row as f32 / ROWS as f32);
            let color = preview(tinted([at.x, at.y], 1.0));
            mesh.colored_vertex(rect.min + at * rect.size(), color);
            if row < ROWS && column < COLUMNS {
                let corner = row * (COLUMNS + 1) + column;
                let below = corner + COLUMNS + 1;
                mesh.add_triangle(corner, corner + 1, below);
                mesh.add_triangle(corner + 1, below + 1, below);
            }
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_what_is_kept() {
        for (text, value) in [
            ("0.1", 0.1),
            ("0,1", 0.1),
            (" -2.35 ", -2.35),
            ("1e3", 1000.0),
            (".5", 0.5),
        ] {
            assert_eq!(parse(text), Some(value), "{text}");
        }
        for text in ["", "-", "um", "nan", "inf", "1 2"] {
            assert_eq!(parse(text), None, "{text}");
        }
        assert_eq!(parse("-0").unwrap().to_string(), "0");
    }

    #[test]
    fn numbers_are_short_but_never_hidden() {
        assert_eq!(shown(0.1), "0.1");
        assert_eq!(shown(1.0 / 3.0), "0.3333");
        assert_eq!(shown(12.0), "12");
        assert_eq!(shown(0.99999), "1");
        assert_eq!(shown(0.00001), "1e-5");
        assert_eq!(round(0.30000001, 0.01).to_string(), "0.3");
        assert_eq!(round(0.12345, 0.005).to_string(), "0.125");
        assert_eq!(round(1234.0, 10.0).to_string(), "1230");
    }

    #[test]
    fn a_tint_and_a_strength_make_the_color_again() {
        for color in [
            [0.8, 0.2, 0.1],
            [14.0, 12.0, 9.0],
            [0.0, 0.5, 1.0],
            [0.5, 0.5, 0.5],
            [0.0, 0.0, 0.3],
        ] {
            let strength = color.into_iter().fold(0.0, f32::max);
            let again = tinted(tint_of(color), strength);
            assert!(close(again, color), "{color:?} {again:?}");
        }
    }
}
