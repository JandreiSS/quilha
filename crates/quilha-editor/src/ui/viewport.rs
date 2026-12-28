//! The picture of the scene in the middle, and all that is drawn over it.

use egui::{
    Align, Color32, ComboBox, FontId, Key, Layout, Painter, PointerButton, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use quilha_engine::glam::{Vec2, Vec3};
use quilha_engine::scene::{ComponentData, ComponentKind, EntityRecord, FieldValue, LightStatus};
use quilha_engine::{Action, Input};

use super::assets::DraggedModel;
use super::handles::{Handles, tag};
use super::nudge::Nudge;
use super::{Act, Pass, Picture, UiOutput, salted, theme, toolbar};
use crate::gizmo::{Gizmo, Handle, Snap};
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
    handles: Handles,
    nudge: Nudge,
    /// Esc was already used in this frame.
    escaped: bool,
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

    /// Whether Esc already gave up on something in this frame, such as a handle.
    pub fn take_escape(&mut self) -> bool {
        std::mem::take(&mut self.escaped)
    }

    pub fn is_pulling(&self) -> bool {
        self.handles.is_pulling()
    }

    /// Someone else goes on from here: what the keys did is done.
    pub fn settle(&mut self, editor: &mut Editor) {
        self.nudge.settle(editor);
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
            self.nudge.settle(pass.editor);
            self.handles.forget();
        } else {
            // All of it before anything is drawn: the lines over the picture and
            // the picture itself are then of the same moment.
            self.navigate(ui, pass.editor, &response);
            let listens = pass.keys
                && !self.flying
                && !self.handles.is_pulling()
                // A handle may be taken in this very frame.
                && !ui.input(|input| input.pointer.any_pressed())
                && ui.memory(|memory| memory.focused().is_none());
            self.escaped = self.nudge.update(ui, pass.editor, listens);
            self.handles.update(ui, pass, &response, self.size);
            self.escaped |= self.handles.take_escape();
            self.select(ui, pass, &response);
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
        let gizmo = pass.editor.gizmo(self.size).filter(|_| !playing);
        let hot = self.hot(ui, gizmo.as_ref(), &response);
        self.markers(ui, pass, &painter, rect, &response, (gizmo.as_ref(), hot));
        if !playing {
            self.handles.draw(ui, pass, rect, gizmo.as_ref(), hot);
        }
        if let Some((caption, value)) = self.nudge.told()
            && let Some(center) = gizmo.as_ref().and_then(Gizmo::center)
        {
            let at = rect.min + vec2(center.x + 20.0, center.y - 44.0);
            let area = tag(
                &painter,
                rect,
                at,
                caption.get(pass.language),
                &value,
                theme::EDGE,
            );
            pass.mark_rect(ui, "viewport/value", area, false);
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
        } else if pressed && response.contains_pointer() && !self.handles.is_pulling() {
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

    /// Selects with a click on anything but a handle.
    fn select(&self, ui: &Ui, pass: &mut Pass<'_>, response: &Response) {
        let now = ui.input(|input| input.pointer.interact_pos());
        if response.clicked_by(PointerButton::Primary)
            && !self.handles.took()
            && let Some(now) = self.cursor(response, now)
        {
            let found = pass.editor.pick(now, self.size);
            pass.edits.push(Edit::Select(found));
        }
    }

    /// The handle under the mouse, if it would take it.
    fn hot(&self, ui: &Ui, gizmo: Option<&Gizmo>, response: &Response) -> Option<Handle> {
        let hover = ui.input(|input| input.pointer.hover_pos());
        let hover = self.cursor(response, hover.filter(|_| response.contains_pointer()))?;
        let free = !self.flying && !self.handles.is_pulling();
        gizmo.filter(|_| free)?.handle_at(hover)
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
        (gizmo, hot): (Option<&Gizmo>, Option<Handle>),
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
            if selected || self.flying || hot.is_some() || self.is_pulling() || !view.enabled() {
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
            // The handle that sizes everything is there.
            let parts = gizmo.filter(|_| selected).map(Gizmo::parts);
            if parts.is_some_and(|parts| parts.iter().any(|part| part.handle == Handle::All)) {
                continue;
            }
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
        } else if let Some(hint) = self.handles.hint() {
            hint.get(language).to_owned()
        } else if self.nudge.told().is_some() {
            note::NUDGE_HINT.get(language).to_owned()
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
        let axes = pass.editor.options.axes;
        let button = egui::Button::new(texts::axes(axes).get(language));
        let button = button.min_size(vec2(130.0, theme::ROW));
        let response = ui.add(button).on_hover_text(Act::Axes.tip(language));
        pass.mark(ui, "tools/axes", &response);
        if response.clicked() {
            pass.acts.push(Act::Axes);
        }
        toolbar::gap(ui);
        let response = ui
            .checkbox(&mut pass.editor.options.snapping, label::SNAP.get(language))
            .on_hover_text(note::SNAP_HELP.get(language));
        pass.mark(ui, "tools/snap", &response);
        steps(ui, pass);
        toolbar::gap(ui);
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

/// How far apart what is snapped to is. To choose one is to want it.
fn steps(ui: &mut Ui, pass: &mut Pass<'_>) {
    let snap = pass.editor.options.snap;
    let lists = [
        ("meters", &Snap::METERS[..], snap.meters),
        ("degrees", &Snap::DEGREES[..], snap.degrees),
    ];
    for (name, choices, now) in lists {
        let language = pass.language;
        let text = |step| match name {
            "meters" => texts::distance(language, step),
            _ => texts::angle(language, step),
        };
        let mark = format!("tools/snap/{name}");
        let combo = ComboBox::from_id_salt(&mark)
            .selected_text(text(now))
            .width(78.0)
            .show_ui(ui, |ui| {
                for &choice in choices {
                    let response = ui.selectable_label(choice == now, text(choice));
                    pass.mark(ui, &format!("{mark}/{choice}"), &response);
                    if response.clicked() {
                        let options = &mut pass.editor.options;
                        options.snapping = true;
                        if name == "meters" {
                            options.snap.meters = choice;
                        } else {
                            options.snap.degrees = choice;
                        }
                    }
                }
            });
        let combo = combo
            .response
            .on_hover_text(note::SNAP_HELP.get(pass.language));
        pass.mark(ui, &mark, &combo);
    }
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
