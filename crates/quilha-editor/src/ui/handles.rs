//! The handles over the selection: taking, pulling and drawing them, and the
//! exact value next to them.

use egui::{
    Color32, CursorIcon, Event, FontId, Key, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use quilha_engine::glam::{Mat4, Vec2};
use quilha_engine::scene::{ComponentData, ComponentKind, Transform};

use super::{Pass, salted, theme, widgets};
use crate::gizmo::{Axes, Drag, Form, Gizmo, Handle, Manner, Part, Pulled, Ring};
use crate::state::{Edit, Editor};
use crate::texts::{self, Text, note};

/// Under the mouse, or in the hand.
const HOT: Color32 = Color32::from_rgb(0xff, 0xdc, 0x5e);
const PLAIN: Color32 = Color32::from_rgb(0xe6, 0xea, 0xf0);
/// Around the lines, to tell them apart from a picture of any color.
const EDGE: Color32 = Color32::from_black_alpha(130);
/// As long as a number in the hand may get.
const LONGEST: usize = 24;

/// What a change started from. It is over when someone else changes it.
pub struct Base {
    pub entity: String,
    before: Option<ComponentData>,
    parent: Mat4,
    /// The draft of the editor is of this change.
    drafted: bool,
}

impl Base {
    /// Of the selection.
    pub fn of(editor: &Editor) -> Option<Self> {
        let entity = editor.selection()?.to_owned();
        Some(Self {
            before: recorded(editor, &entity).cloned(),
            parent: editor.above(&entity),
            entity,
            drafted: false,
        })
    }

    pub fn holds(&self, editor: &Editor) -> bool {
        editor.selection() == Some(&self.entity)
            && recorded(editor, &self.entity) == self.before.as_ref()
            && editor.above(&self.entity) == self.parent
            && self.is_shown(editor) == self.drafted
    }

    fn is_shown(&self, editor: &Editor) -> bool {
        editor.draft().is_some_and(|draft| {
            draft.entity == self.entity && draft.component.kind() == ComponentKind::Transform
        })
    }

    pub fn has_changed(&self) -> bool {
        self.drafted
    }

    /// At once: what is drawn over the picture and the picture are of the same
    /// frame.
    pub fn show(&mut self, editor: &mut Editor, transform: &Transform) {
        if shown(editor, &self.entity) != *transform {
            editor.perform(Edit::Draft {
                entity: self.entity.clone(),
                component: ComponentData::Transform(transform.clone()),
            });
            self.drafted = true;
        }
    }

    /// Leaves everything as it was, unless someone else changed it.
    pub fn cancel(&self, editor: &mut Editor) {
        if self.drafted && self.is_shown(editor) {
            editor.perform(Edit::Cancel);
        }
    }
}

fn recorded<'a>(editor: &'a Editor, entity: &str) -> Option<&'a ComponentData> {
    let record = editor.document().entity(entity)?;
    record.component(ComponentKind::Transform)
}

/// The `Transform` in the picture.
fn shown(editor: &Editor, entity: &str) -> Transform {
    match editor.component(entity, ComponentKind::Transform) {
        Some(ComponentData::Transform(transform)) => transform.clone(),
        _ => Transform::default(),
    }
}

/// A handle in the hand.
struct Pull {
    base: Base,
    drag: Drag,
    manner: Manner,
    pulled: Pulled,
    /// Where the mouse took it. Until it leaves, this is only a click.
    from: Vec2,
    left: bool,
    /// Typed instead of pulled. Empty while the mouse decides.
    typed: String,
    wrong: bool,
}

/// The last pull, whose value can still be typed.
struct After {
    entity: String,
    parent: Mat4,
    drag: Drag,
    manner: Manner,
    pulled: Pulled,
    typing: Option<Typing>,
}

/// The value of the last pull while it is typed. As with the numbers of the
/// inspector, it is a draft as long as it makes sense.
struct Typing {
    text: String,
    /// What there was to begin with: the same is not a change.
    first: String,
    base: Base,
    now: Pulled,
}

impl After {
    /// Until anything else happens to the entity.
    fn holds(&mut self, editor: &Editor) -> bool {
        if let Some(typing) = &self.typing {
            if typing.base.holds(editor) {
                return true;
            }
            // Something else, such as saving, decided what was typed.
            self.pulled = typing.now.clone();
            self.typing = None;
        }
        editor.draft().is_none()
            && editor.selection() == Some(&self.entity)
            && editor.above(&self.entity) == self.parent
            && shown(editor, &self.entity) == self.pulled.transform
    }

    /// Shows what is typed, or what there was if it makes no sense.
    fn follow(&mut self, editor: &mut Editor) {
        let Some(typing) = &mut self.typing else {
            return;
        };
        let exact = exactly(&self.drag, &typing.text, self.manner);
        match exact.filter(|_| typing.text != typing.first) {
            Some(exact) => {
                typing.base.show(editor, &exact.transform);
                typing.now = exact;
            }
            None => {
                typing.base.cancel(editor);
                typing.base.drafted = false;
                typing.now = self.pulled.clone();
            }
        }
    }
}

#[derive(Default)]
pub struct Handles {
    pull: Option<Pull>,
    after: Option<After>,
    /// The button that is down, or was the last one, took a handle.
    took: bool,
    /// Esc was for the handle in this frame.
    escaped: bool,
}

/// What was read from the mouse and the keys.
struct Hand {
    now: Option<Vec2>,
    origin: Option<Vec2>,
    pressed: bool,
    down: bool,
    released: bool,
    escape: bool,
    enter: bool,
    events: Vec<Event>,
}

impl Handles {
    pub fn is_pulling(&self) -> bool {
        self.pull.is_some()
    }

    /// What the keys do for the handle in the hand.
    pub fn hint(&self) -> Option<Text> {
        let pull = self.pull.as_ref()?;
        Some(match pull.drag.handle() {
            Handle::Size(_) => note::SIZE_HINT,
            _ => note::PULL_HINT,
        })
    }

    /// Whether the last click was on a handle, and not on what is behind it.
    pub fn took(&self) -> bool {
        self.took
    }

    /// Whether Esc was already used in this frame.
    pub fn take_escape(&mut self) -> bool {
        std::mem::take(&mut self.escaped)
    }

    /// Lets go, and leaves what was done to the editor.
    pub fn forget(&mut self) {
        self.pull = None;
        self.after = None;
    }

    /// Whether the exact value is being typed, which is then a draft.
    fn typing(&self) -> Option<&Typing> {
        self.after.as_ref()?.typing.as_ref()
    }

    /// Takes, pulls and lets go of a handle. `size` is the one of the picture.
    pub fn update(&mut self, ui: &Ui, pass: &mut Pass<'_>, response: &Response, size: Vec2) {
        self.escaped = false;
        let cursor = |at: Pos2| {
            let at = at - response.rect.min;
            Vec2::new(at.x, at.y)
        };
        let (hand, modifiers) = ui.input(|input| {
            let pointer = &input.pointer;
            let hand = Hand {
                now: pointer.interact_pos().map(cursor),
                origin: pointer.press_origin().map(cursor),
                pressed: pointer.primary_pressed(),
                down: pointer.primary_down(),
                released: pointer.primary_released(),
                escape: input.key_pressed(Key::Escape),
                enter: input.key_pressed(Key::Enter),
                events: input.events.clone(),
            };
            (hand, input.modifiers)
        });
        let manner = Manner {
            snap: pass.editor.snap(modifiers.command),
            even: modifiers.shift,
            centered: modifiers.alt,
        };
        let lost = self.pull.take_if(|pull| {
            !(pull.base.holds(pass.editor) && (hand.down || hand.released || hand.pressed))
        });
        if let Some(lost) = lost {
            lost.base.cancel(pass.editor);
        }
        if hand.pressed {
            self.took = false;
            if response.is_pointer_button_down_on() {
                self.grab(ui, pass, hand.origin.or(hand.now), manner, size);
            }
        }
        self.after.take_if(|after| !after.holds(pass.editor));
        let Some(pull) = &mut self.pull else {
            return;
        };
        if hand.escape {
            pull.base.cancel(pass.editor);
            self.pull = None;
            self.escaped = true;
            return;
        }
        pull.type_in(&hand.events);
        pull.manner = manner;
        pull.left |= hand.now.is_some_and(|now| now != pull.from);
        let pulled = if !pull.typed.is_empty() {
            exactly(&pull.drag, &pull.typed, manner)
        } else if pull.left {
            let view = &pass.editor.view;
            hand.now
                .and_then(|now| pull.drag.update(view.ray(now, size), manner))
        } else {
            Some(pull.drag.again(Manner::default()))
        };
        pull.wrong = pulled.is_none() && !pull.typed.is_empty();
        if let Some(pulled) = pulled {
            pull.base.show(pass.editor, &pulled.transform);
            pull.pulled = pulled;
        }
        let ended = hand.released || (hand.enter && !pull.wrong);
        if ended
            && let Some(pull) = self.pull.take()
            && pull.base.has_changed()
        {
            pass.edits.push(Edit::Commit);
            self.after = Some(After {
                parent: pull.base.parent,
                entity: pull.base.entity,
                drag: pull.drag,
                manner: pull.manner,
                pulled: pull.pulled,
                typing: None,
            });
        }
    }

    fn grab(&mut self, ui: &Ui, pass: &mut Pass<'_>, at: Option<Vec2>, manner: Manner, size: Vec2) {
        let Some(at) = at else {
            return;
        };
        let handle = |editor: &Editor| {
            let gizmo = editor.gizmo(size)?;
            let handle = gizmo.handle_at(at)?;
            gizmo.grab(handle, editor.view.ray(at, size))
        };
        if handle(pass.editor).is_none() {
            return;
        }
        // What was being typed is a step of its own.
        if let Some(id) = ui.memory(|memory| memory.focused()) {
            ui.memory_mut(|memory| memory.surrender_focus(id));
        }
        pass.text_field = None;
        if pass.editor.draft().is_some() || pass.editor.typed().is_some() {
            pass.editor.perform(Edit::Commit);
        }
        let taken = handle(pass.editor).zip(Base::of(pass.editor));
        self.pull = taken.map(|(drag, base)| Pull {
            pulled: drag.again(Manner::default()),
            from: at,
            left: false,
            base,
            drag,
            manner,
            typed: String::new(),
            wrong: false,
        });
        self.took = self.pull.is_some();
        self.after = None;
    }

    /// Draws them, or only the one that is held, and says where they are.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        rect: Rect,
        gizmo: Option<&Gizmo>,
        hot: Option<Handle>,
    ) {
        let painter = ui.painter_at(rect);
        let size = Vec2::new(rect.width(), rect.height());
        let brush = Brush {
            painter: &painter,
            corner: rect.min,
        };
        let world = pass.editor.options.axes == Axes::World;
        if let Some(pull) = &self.pull {
            let handle = pull.drag.handle();
            let view = &pass.editor.view;
            let color = tint(handle);
            if let Some(line) = pull.drag.guide()
                && let Some(ends) = view.line(line, size)
            {
                let faint = Stroke::new(1.0, color.gamma_multiply(0.55));
                painter.line_segment(ends.map(|end| brush.at(end)), faint);
            }
            if let Some(ring) = pull.drag.ring(pull.pulled.amounts[0], view, size) {
                brush.ring(&ring, color);
            }
            let part = pull.drag.part(&pull.pulled, view, size);
            let center = gizmo.and_then(Gizmo::center);
            if let Some(part) = &part {
                if let (Handle::Size(_), Some(center)) = (handle, center) {
                    brush.stem(center, part.at, color);
                }
                if !matches!(handle, Handle::Turn(_)) {
                    brush.part(part, true);
                }
                mark(pass, ui, brush.at(part.at), handle);
            }
            ui.ctx()
                .set_cursor_icon(cursor_icon(handle, center, part.as_ref()));
        } else if let Some(gizmo) = gizmo {
            for part in gizmo.parts().iter().rev() {
                let is_hot = hot == Some(part.handle);
                if let (Handle::Size(_), true, Some(center)) = (part.handle, world, gizmo.center())
                {
                    brush.stem(center, part.at, tint(part.handle));
                }
                brush.part(part, is_hot);
                mark(pass, ui, brush.at(part.at), part.handle);
                if is_hot {
                    let icon = cursor_icon(part.handle, gizmo.center(), Some(part));
                    ui.ctx().set_cursor_icon(icon);
                }
            }
            if let Some(handle) = hot
                && let Some(at) = ui.input(|input| input.pointer.hover_pos())
            {
                let at = at + vec2(18.0, 16.0);
                tag(
                    &painter,
                    rect,
                    at,
                    texts::handle(handle).get(pass.language),
                    "",
                    theme::EDGE,
                );
            }
        }
        self.value(ui, pass, rect, gizmo);
    }

    /// The number next to the handle.
    fn value(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, rect: Rect, gizmo: Option<&Gizmo>) {
        let size = Vec2::new(rect.width(), rect.height());
        let painter = ui.painter_at(rect);
        let beside = |at: Vec2| rect.min + vec2(at.x + 20.0, at.y - 44.0);
        if let Some(pull) = &self.pull {
            let part = pull.drag.part(&pull.pulled, &pass.editor.view, size);
            let Some(at) = part.map(|part| beside(part.at)) else {
                return;
            };
            let handle = pull.drag.handle();
            let (value, edge) = if pull.typed.is_empty() {
                (written(handle, pull.pulled.amounts), theme::EDGE)
            } else {
                let edge = if pull.wrong { theme::ERROR } else { HOT };
                (format!("{}|{}", pull.typed, unit(handle)), edge)
            };
            let area = tag(
                &painter,
                rect,
                at,
                texts::handle(handle).get(pass.language),
                &value,
                edge,
            );
            pass.mark_rect(ui, "viewport/value", area, false);
            return;
        }
        let typing = self.typing().is_some();
        let Some(after) = &mut self.after else {
            return;
        };
        let handle = after.drag.handle();
        let part = gizmo.and_then(|gizmo| {
            let mut parts = gizmo.parts().iter();
            let part = parts.find(|part| part.handle == handle);
            part.map(|part| part.at).or(gizmo.center())
        });
        // What is being typed stays in sight, wherever the camera goes.
        let middle = typing.then(|| rect.center());
        let Some(at) = part.map(beside).or(middle) else {
            return;
        };
        let id = salted(&["exact value"]);
        let Some(typing) = &mut after.typing else {
            let value = written(handle, after.pulled.amounts);
            let area = tag_area(
                &painter,
                rect,
                at,
                texts::handle(handle).get(pass.language),
                &value,
            );
            // Also for a drag, or it would go to what is behind.
            let label = ui.interact(area, id.with("label"), Sense::click_and_drag());
            let edge = if label.hovered() { HOT } else { theme::EDGE };
            tag(
                &painter,
                rect,
                at,
                texts::handle(handle).get(pass.language),
                &value,
                edge,
            );
            pass.mark(ui, "viewport/value", &label);
            if label.clicked() {
                let text = editable(handle, after.pulled.amounts);
                widgets::select_all(ui, id, &text);
                after.typing = Base::of(pass.editor).map(|base| Typing {
                    first: text.clone(),
                    text,
                    base,
                    now: after.pulled.clone(),
                });
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            label.on_hover_text(note::EXACT_VALUE_HELP.get(pass.language));
            return;
        };
        let caption = texts::handle(handle).get(pass.language);
        let area = tag_area(&painter, rect, at, caption, "0000000000000");
        painter.rect_filled(area, theme::RADIUS, theme::RAISED);
        let galley = painter.layout_no_wrap(caption.to_owned(), small(), theme::WEAK);
        let left = area.left() + 10.0 + galley.size().x + 8.0;
        let middle = area.center().y - galley.size().y * 0.5;
        painter.galley(pos2(area.left() + 10.0, middle), galley, theme::WEAK);
        let field = Rect::from_min_max(pos2(left, area.top() + 2.0), area.max - vec2(4.0, 2.0));
        let width = field.width();
        let edit = widgets::field(&mut typing.text, id).desired_width(width);
        let response = ui.put(field, edit);
        pass.mark(ui, "viewport/value", &response);
        let valid = exactly(&after.drag, &typing.text, after.manner).is_some();
        let edge = if valid { HOT } else { theme::ERROR };
        let stroke = Stroke::new(1.0, edge);
        painter.rect_stroke(area, theme::RADIUS, stroke, StrokeKind::Inside);
        if response.changed() {
            after.follow(pass.editor);
            ui.ctx().request_repaint();
        }
        if response.has_focus() {
            return;
        }
        let (escape, enter) = ui.input(|input| {
            (
                input.key_pressed(Key::Escape),
                input.key_pressed(Key::Enter),
            )
        });
        if enter && !valid {
            // To be corrected.
            ui.memory_mut(|memory| memory.request_focus(id));
            return;
        }
        if let Some(typing) = after.typing.take() {
            if escape {
                typing.base.cancel(pass.editor);
            } else {
                after.pulled = typing.now;
                if typing.base.has_changed() {
                    pass.edits.push(Edit::Commit);
                }
            }
        }
    }
}

impl Pull {
    /// Numbers go to the value while a handle is in the hand.
    fn type_in(&mut self, events: &[Event]) {
        let many = self.drag.handle().amounts() > 1;
        for event in events {
            match event {
                Event::Text(text) => {
                    let known = |c: &char| {
                        c.is_ascii_digit() || matches!(c, '.' | ',' | '-') || (many && *c == ' ')
                    };
                    self.typed.extend(text.chars().filter(known));
                    self.typed.truncate(LONGEST);
                }
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    ..
                } => {
                    self.typed.pop();
                }
                _ => {}
            }
        }
    }
}

/// With what was typed, or `None` if it makes no sense.
fn exactly(drag: &Drag, text: &str, manner: Manner) -> Option<Pulled> {
    let numbers = text.split_whitespace().map(widgets::parse);
    let numbers: Vec<f64> = numbers
        .map(|number| number.map(f64::from))
        .collect::<Option<_>>()?;
    drag.exactly(&numbers, manner)
}

fn axes(handle: Handle) -> &'static [&'static str] {
    match handle {
        Handle::Plane(0) => &["Y ", "Z "],
        Handle::Plane(1) => &["X ", "Z "],
        Handle::Plane(_) => &["X ", "Y "],
        _ => &[""],
    }
}

fn unit(handle: Handle) -> &'static str {
    match handle {
        Handle::Turn(_) => "°",
        Handle::All => "",
        _ => " m",
    }
}

/// With as many decimals all along the drag, for it to be read.
fn written(handle: Handle, amounts: [f64; 2]) -> String {
    let numbers = axes(handle).iter().zip(amounts).map(|(axis, amount)| {
        // Adding zero turns -0 into 0.
        let round = |by: f64| (amount * by).round() / by + 0.0;
        match handle {
            Handle::Turn(_) => format!("{:+.1}", round(10.0)),
            Handle::Size(_) => format!("{:.3}", round(1000.0)),
            Handle::All => format!("× {:.3}", round(1000.0)),
            _ => format!("{axis}{:+.3}", round(1000.0)),
        }
    });
    let numbers: Vec<String> = numbers.collect();
    format!("{}{}", numbers.join("   "), unit(handle))
}

/// To start typing from.
fn editable(handle: Handle, amounts: [f64; 2]) -> String {
    let amounts = amounts.into_iter().take(handle.amounts());
    let numbers = amounts.map(|amount| widgets::round(amount, 1e-4).to_string());
    numbers.collect::<Vec<_>>().join(" ")
}

fn tint(handle: Handle) -> Color32 {
    match handle {
        Handle::Move(axis) | Handle::Plane(axis) | Handle::Size(axis) | Handle::Turn(axis) => {
            theme::AXES[axis]
        }
        Handle::All => PLAIN,
    }
}

fn mark(pass: &mut Pass<'_>, ui: &Ui, at: Pos2, handle: Handle) {
    let area = Rect::from_center_size(at, vec2(8.0, 8.0));
    let name = format!("viewport/handle/{}", handle.name());
    pass.mark_rect(ui, &name, area, true);
}

fn cursor_icon(handle: Handle, center: Option<Vec2>, part: Option<&Part>) -> CursorIcon {
    match (handle, center, part) {
        (Handle::Move(_) | Handle::Plane(_), ..) => CursorIcon::Move,
        (Handle::Turn(_), ..) => CursorIcon::PointingHand,
        (Handle::Size(_), Some(center), Some(part)) => {
            // Along the arrow, in one of the four that there are.
            let way = part.at - center;
            let eighths = (way.y.atan2(way.x) / std::f32::consts::FRAC_PI_4).round() as i32;
            match eighths.rem_euclid(4) {
                0 => CursorIcon::ResizeHorizontal,
                1 => CursorIcon::ResizeNwSe,
                2 => CursorIcon::ResizeVertical,
                _ => CursorIcon::ResizeNeSw,
            }
        }
        _ => CursorIcon::ResizeNeSw,
    }
}

fn small() -> FontId {
    theme::font(theme::BODY)
}

/// Where [`tag`] draws, always inside of the picture.
fn tag_area(painter: &Painter, rect: Rect, at: Pos2, caption: &str, value: &str) -> Rect {
    let width = |text: &str, size: f32| {
        let font = if size > 13.0 {
            theme::strong(size)
        } else {
            theme::font(size)
        };
        let galley = painter.layout_no_wrap(text.to_owned(), font, theme::TEXT);
        galley.size().x
    };
    let between = if value.is_empty() { 0.0 } else { 8.0 };
    let whole = width(caption, 13.0) + between + width(value, 15.0) + 20.0;
    let size = vec2(whole, if value.is_empty() { 22.0 } else { 28.0 });
    let inside = rect.shrink(8.0);
    let most = (inside.max - size).max(inside.min);
    Rect::from_min_size(at.clamp(inside.min, most), size)
}

/// A few words over the picture.
pub fn tag(
    painter: &Painter,
    rect: Rect,
    at: Pos2,
    caption: &str,
    value: &str,
    edge: Color32,
) -> Rect {
    let area = tag_area(painter, rect, at, caption, value);
    let back = theme::RAISED.gamma_multiply(0.96);
    painter.rect(
        area,
        theme::RADIUS,
        back,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    let caption = painter.layout_no_wrap(caption.to_owned(), small(), theme::WEAK);
    let left = area.left() + 10.0;
    let top = area.center().y - caption.size().y * 0.5;
    let next = left + caption.size().x + 8.0;
    painter.galley(pos2(left, top), caption, theme::WEAK);
    let font = theme::strong(15.0);
    let value = painter.layout_no_wrap(value.to_owned(), font, theme::BRIGHT);
    let top = area.center().y - value.size().y * 0.5;
    painter.galley(pos2(next, top), value, theme::BRIGHT);
    area
}

struct Brush<'a> {
    painter: &'a Painter,
    /// Of the picture.
    corner: Pos2,
}

impl Brush<'_> {
    fn at(&self, point: Vec2) -> Pos2 {
        self.corner + vec2(point.x, point.y)
    }

    fn all(&self, points: &[Vec2]) -> Vec<Pos2> {
        points.iter().map(|&point| self.at(point)).collect()
    }

    /// A line with a dark edge.
    fn line(&self, points: Vec<Pos2>, width: f32, color: Color32) {
        let edge = Stroke::new(width + 2.0, EDGE);
        self.painter.add(Shape::line(points.clone(), edge));
        self.painter
            .add(Shape::line(points, Stroke::new(width, color)));
    }

    /// The head of an arrow, `long` points from its base to `tip`.
    fn head(&self, tip: Pos2, along: egui::Vec2, long: f32, color: Color32) {
        let base = tip - along * long;
        let side = along.rot90() * long * 0.46;
        let corners = |out: f32| {
            vec![
                tip + along * out * 1.6,
                base + side * (1.0 + out * 0.22) - along * out,
                base - side * (1.0 + out * 0.22) - along * out,
            ]
        };
        let shape = |out, color| Shape::convex_polygon(corners(out), color, Stroke::NONE);
        self.painter.add(shape(1.0, EDGE));
        self.painter.add(shape(0.0, color));
    }

    /// From the center to a cube that has no arrow on its way.
    fn stem(&self, center: Vec2, end: Vec2, color: Color32) {
        let ends = vec![self.at(center), self.at(end)];
        self.line(ends, 1.0, color.gamma_multiply(0.8));
    }

    fn part(&self, part: &Part, is_hot: bool) {
        let color = if is_hot { HOT } else { tint(part.handle) };
        let wider = if is_hot { 1.0 } else { 0.0 };
        match &part.form {
            Form::Arrow([start, head]) => {
                let (start, tip) = (self.at(*start), self.at(*head));
                let along = (tip - start).normalized();
                self.line(vec![start, tip - along * 9.0], 3.0 + wider, color);
                self.head(tip, along, 13.0 + wider, color);
            }
            Form::Arc(points) => {
                let points = self.all(points);
                let [first, second, .., before, last] = points[..] else {
                    return;
                };
                // The heads take the place of the ends of the line.
                let inner = points[2..points.len() - 2].to_vec();
                self.line(inner, 2.5 + wider, color);
                let long = 10.0 + wider;
                self.head(first, (first - second).normalized(), long, color);
                self.head(last, (last - before).normalized(), long, color);
            }
            Form::Square(corners) => {
                let fill = color.gamma_multiply(if is_hot { 0.75 } else { 0.5 });
                let corners = self.all(corners);
                let edge = Stroke::new(3.0, EDGE);
                self.painter.add(Shape::closed_line(corners.clone(), edge));
                let edge = Stroke::new(1.2 + wider * 0.6, color);
                self.painter.add(Shape::convex_polygon(corners, fill, edge));
            }
            Form::Cube(outline, faces) => {
                let outline = self.all(outline);
                let edge = Stroke::new(3.0 + wider, EDGE);
                self.painter.add(Shape::closed_line(outline.clone(), edge));
                // Behind the faces, or there would be gaps where they meet.
                let back = Shape::convex_polygon(outline, color, Stroke::NONE);
                self.painter.add(back);
                for (corners, light) in faces {
                    let shade = color.lerp_to_gamma(Color32::BLACK, 1.0 - light);
                    let face = self.all(corners);
                    self.painter
                        .add(Shape::convex_polygon(face, shade, Stroke::NONE));
                }
            }
        }
    }

    fn ring(&self, ring: &Ring, color: Color32) {
        let center = self.at(ring.center);
        let sweep = self.all(&ring.sweep);
        let mut fan = egui::Mesh::default();
        let fill = HOT.gamma_multiply(0.3);
        fan.colored_vertex(center, fill);
        for &point in &sweep {
            fan.colored_vertex(point, fill);
        }
        for next in 2..=sweep.len() as u32 {
            fan.add_triangle(0, next - 1, next);
        }
        self.painter.add(Shape::mesh(fan));
        self.line(self.all(&ring.line), 1.6, color);
        if let [first, .., last] = sweep[..] {
            self.line(vec![center, first], 1.2, color);
            self.line(sweep.clone(), 3.5, HOT);
            self.line(vec![center, last], 1.8, HOT);
            self.painter.circle(last, 5.0, HOT, Stroke::new(1.5, EDGE));
        }
    }
}
