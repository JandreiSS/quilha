//! The picture of the scene in the middle, and all that is drawn over it.

use egui::{
    Align, Color32, ComboBox, CursorIcon, FontId, Key, Layout, Painter, PointerButton, Pos2, Rect,
    Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use quilha_engine::glam::{Vec2, Vec3};
use quilha_engine::scene::{ComponentData, ComponentKind, EntityRecord, FieldValue, LightStatus};
use quilha_engine::{Action, Input};

use super::assets::DraggedModel;
use super::{Act, Pass, Picture, UiOutput, salted, theme, toolbar};
use crate::gizmo::{Drag, Gizmo, Handle, Tool};
use crate::state::{Colliders, Edit, Editor};
use crate::texts::{self, Text, label, note};

/// Behind text that is over the picture.
const VEIL: Color32 = Color32::from_rgba_premultiplied(14, 16, 19, 205);
/// Lines of the grid on each side of the camera.
const GRID_REACH: i32 = 30;
/// Meters that one step of the wheel goes, for each point it scrolls.
const WHEEL: f32 = 0.02;

#[derive(Default)]
pub struct Viewport {
    /// In points.
    size: Vec2,
    flying: bool,
    pull: Option<Pull>,
}

/// A handle in the hand.
struct Pull {
    /// Only this one is moved, whatever is selected meanwhile.
    entity: String,
    handle: Handle,
    drag: Drag,
}

/// Between the world and the screen.
struct Lens<'a> {
    editor: &'a Editor,
    painter: Painter,
    rect: Rect,
    size: Vec2,
}

impl Lens<'_> {
    fn on_screen(&self, at: Vec2) -> Pos2 {
        self.rect.min + vec2(at.x, at.y)
    }

    fn point(&self, point: Vec3) -> Option<Pos2> {
        let at = self.editor.view.project(point, self.size)?;
        Some(self.on_screen(at))
    }

    fn line(&self, line: [Vec3; 2], stroke: impl Into<Stroke>) {
        if let Some(ends) = self.editor.view.line(line, self.size) {
            let ends = ends.map(|end| self.on_screen(end));
            self.painter.line_segment(ends, stroke);
        }
    }
}

impl Viewport {
    /// Of the picture, in points. Zero before the first frame.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    pub fn is_flying(&self) -> bool {
        self.flying
    }

    /// Lets go of a handle. Returns whether one was being pulled.
    pub fn cancel(&mut self) -> bool {
        self.pull.take().is_some()
    }

    pub fn is_pulling(&self) -> bool {
        self.pull.is_some()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        picture: Option<Picture>,
        output: &mut UiOutput,
    ) {
        let frame = egui::Frame::new()
            .fill(theme::PANEL)
            .inner_margin(egui::Margin::symmetric(10, 6));
        egui::Panel::top("tools")
            .frame(frame)
            .show(ui, |ui| tools(ui, pass));

        let scale = ui.pixels_per_point();
        // Between pixels, the picture would be blurred.
        let whole = |v: f32| (v * scale).round() / scale;
        let rect = ui.available_rect_before_wrap();
        let rect = Rect::from_min_max(
            pos2(whole(rect.left()), whole(rect.top())),
            pos2(whole(rect.right()), whole(rect.bottom())),
        );
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        pass.mark(ui, "viewport", &response);
        if rect.width() < 8.0 || rect.height() < 8.0 {
            self.flying = false;
            return;
        }
        self.size = Vec2::new(rect.width(), rect.height());
        let pixels = rect.size() * scale;
        output.viewport = Some((pixels.x.round() as u32, pixels.y.round() as u32));

        let playing = pass.editor.is_playing();
        if playing {
            self.flying = false;
            self.pull = None;
        } else {
            self.navigate(ui, pass.editor, &response);
            self.pull(ui, pass, &response);
            self.place(ui, pass, &response);
        }
        output.look = self.flying;

        let painter = ui.painter_at(rect);
        if let Some(picture) = picture {
            paint_picture(&painter, rect, picture);
        }
        let outlines = pass.editor.outlines();
        let lens = Lens {
            editor: pass.editor,
            painter: painter.clone(),
            rect,
            size: self.size,
        };
        if lens.editor.options.grid {
            grid(&lens);
        }
        let mut kinds: Vec<Solid> = Vec::new();
        for outline in &outlines {
            let solid = Solid::of(lens.editor, &outline.entity);
            if !kinds.contains(&solid) {
                kinds.push(solid);
            }
            for &line in &outline.lines {
                lens.line(line, Stroke::new(1.0, solid.color()));
            }
        }
        selection(&lens);
        self.markers(ui, pass, &painter, rect, &response);
        if !playing {
            self.handles(ui, pass, &painter, rect, &response);
        }

        self.notes(ui, pass, rect, &mut kinds);
        if playing {
            game(ui, pass, rect);
        }
    }

    /// Flies with the right button, and comes closer with the wheel.
    fn navigate(&mut self, ui: &Ui, editor: &mut Editor, response: &Response) {
        let held = ui.input(|input| input.pointer.secondary_down());
        let pressed = ui.input(|input| input.pointer.button_pressed(PointerButton::Secondary));
        if !held {
            self.flying = false;
        } else if pressed && response.contains_pointer() && self.pull.is_none() {
            self.flying = true;
            // The keys are for the camera now, not for a field.
            if let Some(id) = ui.memory(|memory| memory.focused()) {
                ui.memory_mut(|memory| memory.surrender_focus(id));
            }
        }
        if self.flying {
            let (input, dt) = ui.input(|input| {
                // A mouse that is held only tells how much it moved.
                let moved = input.pointer.motion().unwrap_or(input.pointer.delta());
                let mut fly = Input::default().with_look(Vec2::new(moved.x, moved.y));
                for (key, action) in [
                    (Key::W, Action::Forward),
                    (Key::S, Action::Back),
                    (Key::A, Action::Left),
                    (Key::D, Action::Right),
                    (Key::ArrowUp, Action::Forward),
                    (Key::ArrowDown, Action::Back),
                    (Key::ArrowLeft, Action::Left),
                    (Key::ArrowRight, Action::Right),
                    (Key::E, Action::Up),
                    (Key::Q, Action::Down),
                ] {
                    if input.key_down(key) {
                        fly = fly.with_held(action);
                    }
                }
                if input.modifiers.shift {
                    fly = fly.with_held(Action::Fast);
                }
                (fly, input.stable_dt.min(0.1))
            });
            editor.fly(&input, dt);
            ui.ctx().request_repaint();
        } else if response.contains_pointer() {
            let scrolled = ui.input(|input| input.smooth_scroll_delta().y);
            if scrolled != 0.0 {
                let camera = &mut editor.view.camera;
                camera.position += camera.forward() * scrolled * WHEEL;
            }
        }
    }

    /// Where the mouse is in the picture.
    fn cursor(&self, response: &Response, at: Option<Pos2>) -> Option<Vec2> {
        let at = at? - response.rect.min;
        Some(Vec2::new(at.x, at.y))
    }

    /// Selects with a click, and changes the selection with its handles.
    fn pull(&mut self, ui: &Ui, pass: &mut Pass<'_>, response: &Response) {
        let editor = &mut *pass.editor;
        let (origin, now, ctrl, down) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.press_origin(),
                pointer.interact_pos(),
                input.modifiers.command,
                pointer.primary_down(),
            )
        });
        let now = self.cursor(response, now);
        let lost = self.pull.take_if(|pull| {
            let selected = editor.selection() == Some(pull.entity.as_str());
            !selected || !(down || response.drag_stopped())
        });
        if let Some(lost) = lost
            && editor
                .draft()
                .is_some_and(|draft| draft.entity == lost.entity)
        {
            editor.perform(Edit::Cancel);
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(entity) = editor.selection().map(str::to_owned)
            && let Some(origin) = self.cursor(response, origin)
            && let Some(gizmo) = editor.gizmo(self.size)
            && let Some(handle) = gizmo.handle_at(&editor.view, self.size, origin)
        {
            let ray = editor.view.ray(origin, self.size);
            self.pull = gizmo.grab(handle, ray).map(|drag| Pull {
                entity,
                handle,
                drag,
            });
        }
        if let Some(pull) = &mut self.pull
            && let Some(now) = now
        {
            let ray = editor.view.ray(now, self.size);
            if let Some(transform) = pull.drag.update(ray, editor.snap(ctrl)) {
                // At once, or the handles would stay a frame behind the picture.
                editor.perform(Edit::Draft {
                    entity: pull.entity.clone(),
                    component: ComponentData::Transform(transform),
                });
            }
            // Esc ends a drag of egui too, but it is to drop what was done.
            let dropped = ui.input(|input| input.key_pressed(Key::Escape));
            if response.drag_stopped() && !dropped {
                self.pull = None;
                pass.edits.push(Edit::Commit);
            }
        } else if response.clicked_by(PointerButton::Primary)
            && let Some(now) = now
        {
            let gizmo = editor.gizmo(self.size);
            let on_handle =
                gizmo.is_some_and(|gizmo| gizmo.handle_at(&editor.view, self.size, now).is_some());
            if !on_handle {
                let found = editor.pick(now, self.size);
                pass.edits.push(Edit::Select(found));
            }
        }
    }

    /// Puts a model that was dropped here or chosen in the list.
    fn place(&self, ui: &Ui, pass: &mut Pass<'_>, response: &Response) {
        let snap = pass.editor.snap(ui.input(|input| input.modifiers.command));
        let mut put = pass.place.take().map(|model| (model, None));
        let now = ui.input(|input| input.pointer.interact_pos());
        let now = self.cursor(response, now);
        if let Some(model) = response.dnd_release_payload::<DraggedModel>() {
            put = Some((model.0.clone(), now));
        }
        if let Some((model, at)) = put {
            let at = pass.editor.place_at(at, self.size, snap);
            pass.edits.push(Edit::PlaceModel { model, at });
        }
    }

    /// What has no shape is a sign that can be clicked.
    fn markers(
        &self,
        ui: &Ui,
        pass: &mut Pass<'_>,
        painter: &Painter,
        rect: Rect,
        view: &Response,
    ) {
        let selection = pass.editor.selection().map(str::to_owned);
        let markers: Vec<(String, Pos2)> = pass
            .editor
            .markers()
            .into_iter()
            .filter_map(|(id, place)| {
                let at = pass.editor.view.project(place, self.size)?;
                Some((id.to_owned(), rect.min + vec2(at.x, at.y)))
            })
            .filter(|(_, at)| rect.contains(*at))
            .collect();
        for (id, at) in markers {
            let selected = selection.as_deref() == Some(id.as_str());
            let area = Rect::from_center_size(at, vec2(24.0, 24.0));
            let mark = format!("viewport/marker/{id}");
            let mut hovered = false;
            if selected || self.flying || self.pull.is_some() || !view.enabled() {
                // The handles are there.
                pass.mark_rect(ui, &mark, area, false);
            } else {
                let response = ui.interact(area, salted(&["marker", &id]), Sense::click());
                pass.mark(ui, &mark, &response);
                hovered = response.hovered();
                if response.clicked() {
                    pass.edits.push(Edit::Select(Some(id.clone())));
                }
            }
            let Some(record) = pass.editor.document().entity(&id) else {
                continue;
            };
            let color = if selected || hovered {
                theme::ACCENT
            } else {
                theme::TEXT
            };
            painter.circle(at, 12.0, VEIL, Stroke::new(1.0, color));
            sign(painter, at, record, color);
            if selected || hovered {
                let font = FontId::proportional(13.0);
                let galley = painter.layout_no_wrap(record.name.clone(), font, theme::BRIGHT);
                let size = galley.size() + vec2(12.0, 4.0);
                let back = Rect::from_center_size(at + vec2(0.0, 26.0), size);
                painter.rect_filled(back, theme::RADIUS, VEIL);
                painter.galley(back.min + vec2(6.0, 2.0), galley, theme::BRIGHT);
            }
        }
    }

    fn handles(
        &self,
        ui: &Ui,
        pass: &mut Pass<'_>,
        painter: &Painter,
        rect: Rect,
        response: &Response,
    ) {
        let Some(gizmo) = pass.editor.gizmo(self.size) else {
            return;
        };
        let hover = ui.input(|input| input.pointer.hover_pos());
        let hover = self.cursor(response, hover.filter(|_| response.contains_pointer()));
        let held = self.pull.as_ref().map(|pull| pull.handle);
        let hot = held.or_else(|| {
            let cursor = hover.filter(|_| !self.flying)?;
            gizmo.handle_at(&pass.editor.view, self.size, cursor)
        });
        if hot.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        let lens = Lens {
            editor: pass.editor,
            painter: painter.clone(),
            rect,
            size: self.size,
        };
        let tool = lens.editor.options.tool;
        let drawn = draw_handles(&lens, &gizmo, tool, hot);
        for (handle, at) in drawn {
            let name = match handle {
                Handle::Axis(axis) => ["x", "y", "z"][axis],
                Handle::Plane(axis) => ["yz", "xz", "xy"][axis],
                Handle::All => "all",
            };
            let area = Rect::from_center_size(at, vec2(8.0, 8.0));
            pass.mark_rect(ui, &format!("viewport/handle/{name}"), area, true);
        }
    }

    /// Small texts at the corners.
    fn notes(&self, ui: &mut Ui, pass: &mut Pass<'_>, rect: Rect, kinds: &mut [Solid]) {
        let language = pass.language;
        let inside = rect.shrink(12.0);
        let line = |top: f32| {
            let min = pos2(inside.left(), top);
            Rect::from_min_size(min, vec2(inside.width(), theme::ROW + 8.0))
        };
        corner(ui, line(inside.top()), |ui| {
            light(ui, pass);
            if pass.editor.is_loading() {
                veil(ui, |ui| {
                    ui.label(note::LOADING.get(language));
                });
            }
        });
        kinds.sort_by_key(|kind| *kind as u8);
        if !kinds.is_empty() {
            let bottom = line(inside.bottom() - theme::ROW - 8.0);
            corner(ui, bottom, |ui| legend(ui, pass, kinds));
        }

        let painter = ui.painter_at(rect);
        if pass.editor.document().entities().is_empty() {
            let font = FontId::proportional(17.0);
            let text = note::EMPTY_VIEW.get(language).to_owned();
            let galley = painter.layout(text, font, theme::BRIGHT, 460.0);
            let size = galley.size() + vec2(40.0, 28.0);
            // Above the middle, where the dialogs open.
            let center = rect.center_top() + vec2(0.0, rect.height() * 0.22);
            let back = Rect::from_center_size(center, size);
            painter.rect_filled(back, theme::RADIUS, VEIL);
            painter.galley(back.min + vec2(20.0, 14.0), galley, theme::BRIGHT);
        }
        let hint = if self.flying {
            note::FLYING_HINT.get(language).to_owned()
        } else if self.pull.is_some() {
            let values = dragged_values(pass.editor);
            format!("{values}   {}", note::DRAG_HINT.get(language))
        } else {
            note::FLY_HINT.get(language).to_owned()
        };
        let font = FontId::proportional(13.0);
        let galley = painter.layout_no_wrap(hint, font, theme::TEXT);
        let size = galley.size() + vec2(20.0, 10.0);
        // The legend has the other end of the line.
        let at = inside.right_bottom() - size;
        let back = Rect::from_min_size(at, size);
        painter.rect_filled(back, theme::RADIUS, VEIL);
        painter.galley(back.min + vec2(10.0, 5.0), galley, theme::TEXT);
    }
}

/// The strip above the picture.
fn tools(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    ui.horizontal_wrapped(|ui| {
        for (name, tool) in [
            ("move", Tool::Move),
            ("turn", Tool::Turn),
            ("scale", Tool::Scale),
        ] {
            let selected = pass.editor.options.tool == tool;
            let act = Act::Tool(tool);
            let button = egui::Button::new(texts::tool(tool).get(language)).selected(selected);
            let response = ui.add(button).on_hover_text(act.tip(language));
            pass.mark(ui, &format!("tools/{name}"), &response);
            if response.clicked() {
                pass.acts.push(act);
            }
        }
        toolbar::gap(ui);
        let tip = texts::snap(language, pass.editor.options.snap);
        let response = ui
            .checkbox(&mut pass.editor.options.snapping, label::SNAP.get(language))
            .on_hover_text(tip);
        pass.mark(ui, "tools/snap", &response);
        let response = ui
            .checkbox(&mut pass.editor.options.grid, label::GRID.get(language))
            .on_hover_text(note::GRID_HELP.get(language));
        pass.mark(ui, "tools/grid", &response);
        toolbar::gap(ui);
        let now = pass.editor.options.colliders;
        let combo = ComboBox::from_id_salt("colliders")
            .selected_text(format!(
                "{}: {}",
                label::COLLIDERS.get(language),
                texts::colliders(now).get(language).to_lowercase()
            ))
            .width(180.0)
            .show_ui(ui, |ui| {
                for (name, choice) in [
                    ("none", Colliders::None),
                    ("selection", Colliders::Selection),
                    ("all", Colliders::All),
                ] {
                    let options = &mut pass.editor.options.colliders;
                    let response = ui.selectable_value(
                        options,
                        choice,
                        texts::colliders(choice).get(language),
                    );
                    pass.mark(ui, &format!("tools/colliders/{name}"), &response);
                }
            });
        let combo = combo
            .response
            .on_hover_text(note::COLLIDERS_HELP.get(language));
        pass.mark(ui, "tools/colliders", &combo);
        toolbar::gap(ui);
        toolbar::act(ui, pass, "tools/frame", label::FRAME, Act::Frame);
    });
}

/// With the scale of the lines over it, even while the panels are being resized
/// and the picture still has the last size.
fn paint_picture(painter: &Painter, rect: Rect, picture: Picture) {
    let (width, height) = (picture.size.0 as f32, picture.size.1 as f32);
    // The angle of the camera is the vertical one, so the height is what counts.
    let shown = width * rect.height() / height;
    let half = (rect.width() / shown).min(1.0) * 0.5;
    let uv = Rect::from_min_max(pos2(0.5 - half, 0.0), pos2(0.5 + half, 1.0));
    let size = vec2(shown.min(rect.width()), rect.height());
    // At the size of the picture there is nothing to round.
    let place = if (shown - rect.width()).abs() < 0.5 {
        rect
    } else {
        Rect::from_center_size(rect.center(), size)
    };
    let uv = if place == rect && half > 0.499 {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
    } else {
        uv
    };
    painter.image(picture.texture, place, uv, Color32::WHITE);
}

fn grid(lens: &Lens<'_>) {
    let eye = lens.editor.view.camera.position;
    let center = [eye.x.round(), eye.z.round()];
    let reach = GRID_REACH as f32;
    for index in -GRID_REACH..=GRID_REACH {
        for along in [0, 1] {
            let across = center[1 - along] + index as f32;
            // Every ten meters it is a little stronger, and in the middle more.
            let strong = match across as i32 {
                0 => 2.2,
                at if at % 10 == 0 => 1.6,
                _ => 1.0,
            };
            const PARTS: i32 = 10;
            for part in 0..PARTS {
                let at = |part: i32| -reach + 2.0 * reach * part as f32 / PARTS as f32;
                let middle = (at(part) + at(part + 1)) * 0.5;
                let far = (middle * middle + (index * index) as f32).sqrt() / reach;
                let light = (1.0 - far).max(0.0) * 60.0 * strong;
                if light < 8.0 {
                    continue;
                }
                let ends = [part, part + 1].map(|part| {
                    let mut point = [across; 2];
                    point[along] = center[along] + at(part);
                    Vec3::new(point[0], 0.0, point[1])
                });
                // Added to the picture, so that it is faint on any color.
                let color = Color32::from_additive_luminance(light as u8);
                lens.line(ends, Stroke::new(1.0, color));
            }
        }
    }
}

/// Boxes around the selection, and fainter around what is below it.
fn selection(lens: &Lens<'_>) {
    let Some(selected) = lens.editor.selection() else {
        return;
    };
    let preview = lens.editor.preview();
    for id in lens.editor.below(selected) {
        let (Some((low, high)), Some(matrix)) = (preview.bounds(&id), preview.matrix(&id)) else {
            continue;
        };
        let own = id == selected;
        let color = if own {
            theme::ACCENT
        } else {
            theme::ACCENT.gamma_multiply(0.4)
        };
        let width = if own { 1.6 } else { 1.0 };
        let corner = |corner: usize| {
            let pick = |axis: usize| [low, high][corner >> axis & 1][axis];
            matrix.transform_point3(Vec3::new(pick(0), pick(1), pick(2)))
        };
        for from in 0..8 {
            for axis in 0..3 {
                let to = from | 1 << axis;
                if to != from {
                    lens.line([corner(from), corner(to)], Stroke::new(width, color));
                }
            }
        }
    }
}

/// Draws the handles, and returns where to take each of them.
fn draw_handles(
    lens: &Lens<'_>,
    gizmo: &Gizmo,
    tool: Tool,
    hot: Option<Handle>,
) -> Vec<(Handle, Pos2)> {
    let mut places = Vec::new();
    for (handle, lines) in gizmo.handles() {
        let is_hot = hot == Some(handle);
        let color = match handle {
            _ if is_hot => Color32::from_rgb(0xff, 0xe0, 0x66),
            Handle::Axis(axis) | Handle::Plane(axis) => theme::AXES[axis],
            Handle::All => theme::TEXT,
        };
        let points: Vec<[Pos2; 2]> = lines
            .iter()
            .filter_map(|&line| lens.editor.view.line(line, lens.size))
            .map(|ends| ends.map(|end| lens.on_screen(end)))
            .collect();
        let Some(last) = points.last() else {
            continue;
        };
        if let Handle::Axis(_) = handle {
            // A dark edge keeps it apart from a picture of any color.
            for ends in &points {
                let edge = Stroke::new(5.0, Color32::from_black_alpha(90));
                lens.painter.line_segment(*ends, edge);
            }
            let width = if is_hot { 3.5 } else { 2.5 };
            for ends in &points {
                lens.painter.line_segment(*ends, Stroke::new(width, color));
            }
            let [from, to] = *last;
            match tool {
                Tool::Move => {
                    let along = (to - from).normalized();
                    let side = along.rot90() * 5.5;
                    let head = vec![
                        to + along * 9.0,
                        to - along * 5.0 + side,
                        to - along * 5.0 - side,
                    ];
                    let head = Shape::convex_polygon(head, color, Stroke::NONE);
                    lens.painter.add(head);
                    places.push((handle, to));
                }
                Tool::Scale => {
                    let head = Rect::from_center_size(to, vec2(10.0, 10.0));
                    lens.painter.rect_filled(head, 1.0, color);
                    places.push((handle, to));
                }
                Tool::Turn => {
                    // The side of the ring that is closest to the camera.
                    let eye = lens.editor.view.camera.position;
                    let near = lines.iter().map(|line| line[0]);
                    let near = near.min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye)));
                    if let Some(at) = near.and_then(|point| lens.point(point)) {
                        places.push((handle, at));
                    }
                }
            }
        } else {
            let corners: Vec<Pos2> = points.iter().map(|ends| ends[0]).collect();
            let sum = corners
                .iter()
                .fold(egui::Vec2::ZERO, |sum, at| sum + at.to_vec2());
            let center = (sum / corners.len() as f32).to_pos2();
            let fill = color.gamma_multiply(if is_hot { 0.55 } else { 0.3 });
            let edge = Stroke::new(1.5, color);
            lens.painter.add(Shape::convex_polygon(corners, fill, edge));
            places.push((handle, center));
        }
    }
    places
}

/// How physics takes a collider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Solid {
    Fixed,
    Dynamic,
    Kinematic,
    Walker,
    Sensor,
}

impl Solid {
    fn of(editor: &Editor, entity: &str) -> Self {
        let document = editor.document();
        let Some(record) = document.entity(entity) else {
            return Self::Fixed;
        };
        if record.component(ComponentKind::Walker).is_some() {
            return Self::Walker;
        }
        let sensor = |data: &ComponentData| data.field("sensor") == Some(FieldValue::Bool(true));
        if record.components.iter().any(sensor) {
            return Self::Sensor;
        }
        // It belongs to the closest body above.
        let mut next = Some(record);
        while let Some(record) = next {
            if let Some(body) = record.component(ComponentKind::Body) {
                return match body.variant() {
                    Some("Dynamic") => Self::Dynamic,
                    Some("Kinematic") => Self::Kinematic,
                    _ => Self::Fixed,
                };
            }
            let parent = record.parent.as_deref();
            next = parent.and_then(|parent| document.entity(parent));
        }
        Self::Fixed
    }

    fn color(self) -> Color32 {
        match self {
            Self::Fixed => Color32::from_rgb(0x5f, 0xd3, 0x9a),
            Self::Dynamic => Color32::from_rgb(0xff, 0xa1, 0x4a),
            Self::Kinematic => Color32::from_rgb(0xd0, 0x8c, 0xff),
            Self::Walker => Color32::from_rgb(0xff, 0x7f, 0xb5),
            Self::Sensor => Color32::from_rgb(0xf0, 0xe0, 0x5a),
        }
    }

    fn label(self) -> Text {
        match self {
            Self::Fixed => label::FIXED,
            Self::Dynamic => label::DYNAMIC,
            Self::Kinematic => label::KINEMATIC,
            Self::Walker => label::WALKER,
            Self::Sensor => label::SENSOR,
        }
    }
}

fn legend(ui: &mut Ui, pass: &mut Pass<'_>, kinds: &[Solid]) {
    let language = pass.language;
    let response = veil(ui, |ui| {
        ui.label(theme::small(label::COLLIDERS.get(language)));
        for kind in kinds {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            let stroke = Stroke::new(2.0, kind.color());
            ui.painter()
                .rect_stroke(rect.shrink(2.0), 1.0, stroke, StrokeKind::Middle);
            ui.label(RichText::new(kind.label().get(language)).size(13.0));
        }
    });
    pass.mark(ui, "viewport/legend", &response);
}

/// Tells that the baked light is old, with a way to make it again.
fn light(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let text = match pass.light {
        _ if pass.editor.is_baking() => label::BAKING.get(language),
        LightStatus::Outdated => note::LIGHT_OLD.get(language),
        LightStatus::Missing => note::LIGHT_MISSING.get(language),
        _ => return,
    };
    let response = veil(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 4.0, theme::WARNING);
        ui.label(text)
            .on_hover_text(texts::light(pass.light).get(language));
        if !pass.editor.is_baking() {
            let label = if pass.editor.has_unsaved() || pass.no_file {
                label::SAVE_AND_BAKE.get(language)
            } else {
                label::BAKE.get(language)
            };
            let tip = texts::light(pass.light).get(language);
            if toolbar::button(ui, pass, "viewport/bake", label, true, tip) {
                pass.edits.push(Edit::Bake);
            }
        }
    });
    pass.mark(ui, "viewport/light", &response);
}

/// The scene stands still while the game runs in its own window.
fn game(ui: &mut Ui, pass: &mut Pass<'_>, rect: Rect) {
    let language = pass.language;
    ui.painter()
        .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
    let size = vec2(380.0, 118.0);
    let card = Rect::from_center_size(rect.center(), size);
    ui.painter()
        .rect_filled(card, egui::CornerRadius::same(8), theme::RAISED);
    let builder = egui::UiBuilder::new()
        .max_rect(card.shrink(16.0))
        .layout(Layout::top_down(Align::Center));
    ui.scope_builder(builder, |ui| {
        ui.label(theme::title(note::PLAYING.get(language)));
        ui.weak(note::PLAYING_MORE.get(language));
        ui.add_space(6.0);
        let label = label::STOP.get(language);
        if toolbar::button(ui, pass, "viewport/stop", label, true, label) {
            pass.edits.push(Edit::StopPlay);
        }
    });
}

/// Contents at the start of a line over the picture.
fn corner(ui: &mut Ui, line: Rect, contents: impl FnOnce(&mut Ui)) {
    let layout = Layout::left_to_right(Align::Center);
    let builder = egui::UiBuilder::new().max_rect(line).layout(layout);
    ui.scope_builder(builder, contents);
}

fn veil(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) -> Response {
    egui::Frame::new()
        .fill(VEIL)
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), contents);
        })
        .response
}

/// What the drag has given so far, as it will be in the file.
fn dragged_values(editor: &Editor) -> String {
    let Some(ComponentData::Transform(transform)) = editor.draft().map(|draft| &draft.component)
    else {
        return String::new();
    };
    let (name, value) = match editor.options.tool {
        Tool::Move => ("position", transform.position),
        Tool::Turn => ("rotation", transform.rotation),
        Tool::Scale => ("scale", transform.scale),
    };
    let name = texts::field(editor.language, "Transform", name);
    let [x, y, z] = value.map(super::widgets::shown);
    format!("{name}  {x}  {y}  {z}")
}

/// What an entity without a shape is, in a few lines around `at`.
fn sign(painter: &Painter, at: Pos2, record: &EntityRecord, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let line = |a: egui::Vec2, b: egui::Vec2| {
        painter.line_segment([at + a, at + b], stroke);
    };
    let has = |kind| record.component(kind).is_some();
    if has(ComponentKind::Walker) {
        painter.circle_stroke(at - vec2(0.0, 4.0), 2.5, stroke);
        line(vec2(0.0, -1.0), vec2(0.0, 3.0));
        line(vec2(-4.0, 1.0), vec2(4.0, 1.0));
        line(vec2(0.0, 3.0), vec2(-3.0, 7.0));
        line(vec2(0.0, 3.0), vec2(3.0, 7.0));
    } else if has(ComponentKind::Camera) {
        let body = Rect::from_center_size(at - vec2(2.0, 0.0), vec2(9.0, 7.0));
        painter.rect_stroke(body, 1.0, stroke, StrokeKind::Middle);
        line(vec2(2.5, -1.0), vec2(7.0, -3.5));
        line(vec2(7.0, -3.5), vec2(7.0, 3.5));
        line(vec2(7.0, 3.5), vec2(2.5, 1.0));
    } else if has(ComponentKind::PointLight) {
        painter.circle_filled(at, 2.8, color);
        for part in 0..8 {
            let angle = std::f32::consts::FRAC_PI_4 * part as f32;
            let ray = egui::Vec2::angled(angle);
            line(ray * 4.8, ray * 7.6);
        }
    } else if has(ComponentKind::SpotLight) {
        line(vec2(-2.0, -6.0), vec2(2.0, -6.0));
        line(vec2(-2.0, -6.0), vec2(-5.5, 3.0));
        line(vec2(2.0, -6.0), vec2(5.5, 3.0));
        line(vec2(-5.5, 3.0), vec2(5.5, 3.0));
        line(vec2(0.0, 5.0), vec2(0.0, 7.5));
    } else {
        // The boxes that hold light.
        let front = Rect::from_center_size(at + vec2(-1.5, 1.5), vec2(8.0, 8.0));
        painter.rect_stroke(front, 0.0, stroke, StrokeKind::Middle);
        line(vec2(-5.5, -2.5), vec2(-2.5, -5.5));
        line(vec2(-2.5, -5.5), vec2(5.5, -5.5));
        line(vec2(2.5, -2.5), vec2(5.5, -5.5));
        line(vec2(5.5, -5.5), vec2(5.5, 2.5));
        line(vec2(2.5, 5.5), vec2(5.5, 2.5));
    }
}
