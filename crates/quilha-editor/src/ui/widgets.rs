//! Fields that tell apart what is being typed or dragged from what is decided.

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Key, Mesh, Popup, PopupCloseBehavior, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};

use super::Pass;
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
    /// Drawn at the left, as X, Y and Z have.
    pub tint: Option<Color32>,
    /// Drawn after the value when it is not being typed.
    pub unit: &'static str,
    pub wrong: bool,
}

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
            let response = ui.put(rect, field(text, id).desired_width(width));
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
        if let Some(tint) = self.tint {
            let strip = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
            ui.painter().rect_filled(strip, theme::RADIUS, tint);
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
        let moved = f64::from(response.drag_delta().x);
        if moved != 0.0 {
            let [low, high] = self.limits.map(|limit| limit.map(f64::from));
            let value = (value + moved * step)
                .max(low.unwrap_or(f64::MIN))
                .min(high.unwrap_or(f64::MAX));
            ui.data_mut(|data| data.insert_temp(exact, value));
            changes.push(Change::Show(round(value, step)));
        }
        if response.drag_stopped() {
            ui.data_mut(|data| data.remove_temp::<f64>(exact));
            changes.push(Change::Keep);
        }
    }

    /// How much a point of the mouse is worth, as a decimal that is short.
    fn step(&self) -> f64 {
        if let [Some(low), Some(high)] = self.limits
            && high - low <= 2.0
        {
            return 0.005;
        }
        match self.value.abs() {
            value if value >= 1000.0 => 10.0,
            value if value >= 100.0 => 1.0,
            value if value >= 10.0 => 0.1,
            _ => 0.01,
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, response: &Response) {
        let hot = response.hovered() || response.dragged();
        let fill = if hot { theme::HOVERED } else { theme::DEEP };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, theme::RADIUS, fill);
        painter.text(
            pos2(rect.left() + 9.0, rect.center().y),
            Align2::LEFT_CENTER,
            format!("{}{}", shown(self.value), self.unit),
            FontId::proportional(15.0),
            ui.visuals().text_color(),
        );
    }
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
/// with Enter, Tab or a click elsewhere.
pub fn text(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    id: Id,
    (entity, place): (&str, TextPlace),
    value: &str,
    hint: &str,
    width: f32,
) -> Response {
    let (_, rect) = ui.allocate_space(theme::field(width));
    let (mut text, wrong) = typed(pass, entity, place, value);
    let editing = has_focus(ui, id);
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
    let (rect, swatch) = ui.allocate_exact_size(theme::field(theme::ROW), Sense::click());
    ui.painter()
        .rect_filled(rect, theme::RADIUS, preview(value));
    let edge = if swatch.hovered() {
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
            ui.set_width(PICKER.x);
            changes = pick_color(ui, pass, name, id, value, limits);
        });
    changes
}

const PICKER: egui::Vec2 = vec2(300.0, 180.0);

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
    let ring = Stroke::new(2.0, Color32::BLACK);
    ui.painter().circle(at, 6.0, preview(value), ring);
    ui.painter()
        .circle_stroke(at, 7.5, Stroke::new(1.0, Color32::WHITE));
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

    ui.horizontal(|ui| {
        ui.label(label::STRENGTH.get(language));
        let number = Number {
            id: id.with("strength"),
            value: strength,
            limits,
            tint: None,
            unit: "",
            wrong: false,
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

/// A small button with an X, drawn because the font has no such sign.
pub fn cross(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, theme::HOVERED);
    }
    let color = if response.hovered() {
        theme::BRIGHT
    } else {
        theme::WEAK
    };
    let arm = 4.5;
    let center = rect.center();
    for side in [-1.0, 1.0] {
        let ends: [Pos2; 2] = [
            center + vec2(-arm, -arm * side),
            center + vec2(arm, arm * side),
        ];
        ui.painter().line_segment(ends, Stroke::new(1.5, color));
    }
    response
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
