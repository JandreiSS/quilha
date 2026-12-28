//! The tree of entities, at the left.

use std::collections::{HashMap, HashSet};

use egui::{
    Align, Align2, Color32, FontId, Layout, Pos2, Rect, Response, RichText, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use quilha_engine::scene::{Command, ComponentData, ComponentKind, EntityRecord};

use super::dialogs::Dialog;
use super::{Act, Pass, salted, theme, toolbar, widgets};
use crate::state::{Edit, Editor, TextPlace};
use crate::texts::{self, Language, fold, label, note};

const INDENT: f32 = 16.0;

pub struct Hierarchy {
    search: String,
    closed: HashSet<String>,
    rename: Option<Rename>,
    keep_place: bool,
    /// To open its parents and scroll to it once it changes.
    selection: Option<String>,
}

struct Rename {
    entity: String,
    started: bool,
}

impl Default for Hierarchy {
    fn default() -> Self {
        Self {
            search: String::new(),
            closed: HashSet::new(),
            rename: None,
            keep_place: true,
            selection: None,
        }
    }
}

/// An entity being dragged to another parent.
struct Dragged(String);

/// One line of the tree.
struct Row<'a> {
    record: &'a EntityRecord,
    depth: usize,
    has_children: bool,
}

impl Hierarchy {
    /// Starts to rename the selection in its row.
    pub fn rename(&mut self, editor: &Editor) {
        let entity = editor
            .selection()
            .and_then(|id| editor.document().entity(id));
        self.rename = entity.map(|record| Rename {
            entity: record.id.clone(),
            started: false,
        });
        // The row may be scrolled away, or not match the search.
        self.search.clear();
        self.selection = None;
    }

    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, dialog: &mut Option<Dialog>) {
        let language = pass.language;
        ui.horizontal(|ui| {
            ui.label(theme::title(label::HIERARCHY.get(language)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                toolbar::act(ui, pass, "hierarchy/create", label::CREATE, Act::Create);
            });
        });
        let search = widgets::field(&mut self.search, salted(&["hierarchy", "search"]))
            .hint_text(label::SEARCH.get(language))
            .desired_width(f32::INFINITY);
        let search = ui.add(search);
        pass.mark(ui, "hierarchy/search", &search);

        egui::Panel::bottom("hierarchy-options")
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                top: 6,
                ..Default::default()
            }))
            .show_separator_line(false)
            .show(ui, |ui| {
                let response = ui
                    .checkbox(&mut self.keep_place, label::KEEP_PLACE.get(language))
                    .on_hover_text(note::KEEP_PLACE_HELP.get(language));
                pass.mark(ui, "hierarchy/keep-place", &response);
            });

        // The rows borrow the document, and what they do changes the pass.
        let records = pass.editor.document().entities().to_vec();
        let selection = pass.editor.selection().map(str::to_owned);
        let changed = selection != self.selection;
        if changed && let Some(entity) = &selection {
            self.open_parents(&records, entity);
        }
        self.selection.clone_from(&selection);

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let rows = self.rows(&records, language);
            if rows.is_empty() {
                let empty = records.is_empty();
                ui.add_space(8.0);
                ui.weak(if empty {
                    label::EMPTY_SCENE.get(language)
                } else {
                    note::NOTHING_FOUND.get(language)
                });
            }
            for row in &rows {
                let selected = selection.as_deref() == Some(row.record.id.as_str());
                let response = self.row(ui, pass, dialog, row, selected);
                if selected && changed {
                    response.scroll_to_me(None);
                }
            }
            self.root(ui, pass);
        });
        ghost(ui, pass);
    }

    fn open_parents(&mut self, records: &[EntityRecord], entity: &str) {
        let find = |id: &str| records.iter().find(|record| record.id == id);
        let mut next = find(entity).and_then(|record| record.parent.as_deref());
        while let Some(parent) = next {
            self.closed.remove(parent);
            next = find(parent).and_then(|record| record.parent.as_deref());
        }
    }

    /// The entities to list, each below its parent. With a search, only the ones
    /// found and what is above them.
    fn rows<'a>(&self, records: &'a [EntityRecord], language: Language) -> Vec<Row<'a>> {
        let search = fold(self.search.trim());
        let mut children: HashMap<Option<&str>, Vec<&EntityRecord>> = HashMap::new();
        for record in records {
            let parent = record.parent.as_deref();
            children.entry(parent).or_default().push(record);
        }
        let mut found = HashSet::new();
        // The document has parents before their children.
        for record in records.iter().rev() {
            let matches = fold(&record.name).contains(&search)
                || record.id.contains(&search)
                || is_one(language, record, &search)
                || found.contains(record.id.as_str());
            if matches {
                found.insert(record.id.as_str());
                found.extend(record.parent.as_deref());
            }
        }
        let mut rows = Vec::new();
        let mut waiting: Vec<(&EntityRecord, usize)> = Vec::new();
        let below = |parent: Option<&str>, depth: usize| -> Vec<(&EntityRecord, usize)> {
            let children = children.get(&parent).into_iter().flatten();
            children.rev().map(|&record| (record, depth)).collect()
        };
        waiting.extend(below(None, 0));
        while let Some((record, depth)) = waiting.pop() {
            if !found.contains(record.id.as_str()) {
                continue;
            }
            rows.push(Row {
                record,
                depth,
                has_children: children.contains_key(&Some(record.id.as_str())),
            });
            if !search.is_empty() || !self.closed.contains(&record.id) {
                waiting.extend(below(Some(&record.id), depth + 1));
            }
        }
        rows
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        dialog: &mut Option<Dialog>,
        row: &Row<'_>,
        selected: bool,
    ) -> Response {
        let language = pass.language;
        let Row { record, depth, .. } = *row;
        let id = record.id.as_str();
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 26.0));
        let response = ui.interact(rect, salted(&["row", id]), Sense::click_and_drag());
        pass.mark(ui, &format!("hierarchy/{id}"), &response);

        let left = rect.left() + 4.0 + INDENT * depth as f32;
        let arrow = Rect::from_min_size(pos2(left, rect.top()), vec2(18.0, rect.height()));
        let name = Rect::from_min_max(pos2(arrow.right() + 2.0, rect.top()), rect.max);

        if let Some(rename) = &mut self.rename
            && rename.entity == id
        {
            let field_id = salted(&["rename", id]);
            let (mut text, _) = widgets::typed(pass, id, TextPlace::Name, &record.name);
            if !rename.started {
                rename.started = true;
                widgets::select_all(ui, field_id, &text);
                ui.memory_mut(|memory| memory.request_focus(field_id));
                response.scroll_to_me(None);
            }
            let field = widgets::field(&mut text, field_id)
                .min_size(vec2(0.0, rect.height()))
                .margin(egui::Margin::symmetric(4, 2))
                .desired_width(name.width());
            let field = ui.put(name, field);
            pass.mark(ui, "hierarchy/rename", &field);
            widgets::follow(pass, &field, id, TextPlace::Name, text);
            if !field.has_focus() {
                self.rename = None;
            }
            return response;
        }

        let fill = if selected {
            theme::SELECTED
        } else if response.hovered() {
            theme::BUTTON
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        let text = if selected { theme::BRIGHT } else { theme::TEXT };

        if row.has_children {
            let toggle = ui.interact(arrow, salted(&["open", id]), Sense::click());
            pass.mark(ui, &format!("hierarchy/{id}/open"), &toggle);
            let open = !self.closed.contains(id) || !self.search.trim().is_empty();
            let color = if toggle.hovered() {
                theme::BRIGHT
            } else {
                theme::WEAK
            };
            ui.painter().add(triangle(arrow.center(), open, color));
            if toggle.clicked() && !self.closed.remove(id) {
                self.closed.insert(id.to_owned());
            }
        }

        let tag = tag(language, record);
        let small = FontId::proportional(13.0);
        let color = if selected { theme::TEXT } else { theme::WEAK };
        let tag = ui.painter().layout_no_wrap(tag.to_owned(), small, color);
        let tag_left = rect.right() - tag.size().x - 8.0;
        let room = tag_left - name.left() - 8.0;
        let label = RichText::new(&record.name).color(text);
        let label = egui::WidgetText::from(label).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            room.max(20.0),
            egui::TextStyle::Body,
        );
        let middle = |height: f32| rect.center().y - height / 2.0;
        let at = pos2(name.left(), middle(label.size().y));
        ui.painter().galley(at, label, text);
        if room > 40.0 {
            let at = pos2(tag_left, middle(tag.size().y));
            ui.painter().galley(at, tag, color);
        }

        self.drag_and_drop(ui, pass, &response, record);
        if response.clicked() || response.secondary_clicked() {
            pass.edits.push(Edit::Select(Some(id.to_owned())));
        }
        if response.double_clicked() {
            self.rename = Some(Rename {
                entity: id.to_owned(),
                started: false,
            });
        }
        response.context_menu(|ui| self.menu(ui, pass, dialog, record));
        response
    }

    fn drag_and_drop(
        &mut self,
        ui: &Ui,
        pass: &mut Pass<'_>,
        response: &Response,
        record: &EntityRecord,
    ) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            egui::DragAndDrop::set_payload(ui.ctx(), Dragged(record.id.clone()));
        }
        let fits = |dragged: &Dragged| !is_below(pass.editor, &record.id, &dragged.0);
        if response
            .dnd_hover_payload::<Dragged>()
            .is_some_and(|dragged| fits(&dragged))
        {
            let stroke = Stroke::new(1.5, theme::ACCENT);
            ui.painter()
                .rect_stroke(response.rect, theme::RADIUS, stroke, StrokeKind::Inside);
        }
        if let Some(dragged) = response.dnd_release_payload::<Dragged>()
            && fits(&dragged)
        {
            self.closed.remove(&record.id);
            self.reparent(pass, &dragged.0, Some(record.id.clone()));
        }
    }

    fn reparent(&self, pass: &mut Pass<'_>, entity: &str, parent: Option<String>) {
        let now = pass.editor.document().entity(entity);
        if now.is_none_or(|record| record.parent == parent) {
            return;
        }
        pass.command(Command::Reparent {
            entity: entity.to_owned(),
            parent,
            keep_place: self.keep_place,
        });
    }

    /// What is left below the rows: a click there selects nothing, and what is
    /// dropped there has no parent anymore.
    fn root(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        let size = vec2(ui.available_width(), ui.available_height().max(40.0));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        pass.mark(ui, "hierarchy/root", &response);
        if response.clicked() {
            pass.edits.push(Edit::Select(None));
        }
        if response.dnd_hover_payload::<Dragged>().is_some() {
            let stroke = Stroke::new(1.5, theme::ACCENT);
            ui.painter()
                .rect_stroke(rect, theme::RADIUS, stroke, StrokeKind::Inside);
            let font = FontId::proportional(13.0);
            let label = label::TO_ROOT.get(language);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font,
                theme::WEAK,
            );
        }
        if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
            self.reparent(pass, &dragged.0, None);
        }
    }

    fn menu(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        dialog: &mut Option<Dialog>,
        record: &EntityRecord,
    ) {
        let language = pass.language;
        ui.set_min_width(210.0);
        let id = &record.id;
        let mut item = |ui: &mut Ui, name: &str, label: &str, keys: &str, enabled: bool| {
            let button = egui::Button::new(label).shortcut_text(theme::small(keys));
            let response = ui.add_enabled(enabled, button);
            pass.mark(ui, &format!("menu/{name}"), &response);
            response.clicked()
        };
        let mut chosen = None;
        if item(ui, "create", label::CREATE_BELOW.get(language), "", true) {
            *dialog = Some(Dialog::create(Some(id.clone())));
        }
        if item(ui, "rename", label::RENAME.get(language), "F2", true) {
            self.rename = Some(Rename {
                entity: id.clone(),
                started: false,
            });
        }
        if item(ui, "frame", label::FRAME.get(language), "F", true) {
            chosen = Some(Act::Frame);
        }
        if item(
            ui,
            "duplicate",
            label::DUPLICATE.get(language),
            "Ctrl+D",
            true,
        ) {
            chosen = Some(Act::Duplicate);
        }
        let to_root = item(
            ui,
            "to-root",
            label::TO_ROOT.get(language),
            "",
            record.parent.is_some(),
        );
        ui.separator();
        if item(ui, "open-all", label::OPEN_ALL.get(language), "", true) {
            self.closed.clear();
        }
        let close_all = item(ui, "close-all", label::CLOSE_ALL.get(language), "", true);
        ui.separator();
        if item(ui, "delete", label::DELETE.get(language), "Delete", true) {
            chosen = Some(Act::Delete);
        }
        // The right click already selected it.
        pass.acts.extend(chosen);
        if to_root {
            self.reparent(pass, id, None);
        }
        if close_all {
            let parents = pass.editor.document().entities().iter();
            self.closed = parents.filter_map(|record| record.parent.clone()).collect();
        }
    }
}

/// Whether `entity` is `other` or somewhere below it.
fn is_below(editor: &Editor, entity: &str, other: &str) -> bool {
    let mut next = Some(entity);
    while let Some(id) = next {
        if id == other {
            return true;
        }
        next = editor
            .document()
            .entity(id)
            .and_then(|record| record.parent.as_deref());
    }
    false
}

/// The name of what is dragged, next to the mouse.
fn ghost(ui: &Ui, pass: &Pass<'_>) {
    if let Some(dragged) = egui::DragAndDrop::payload::<Dragged>(ui.ctx()) {
        drag_label(ui, super::name_of(pass.editor, &dragged.0));
    }
}

/// A label that follows the mouse during a drag.
pub fn drag_label(ui: &Ui, text: &str) {
    let Some(at) = ui.ctx().pointer_interact_pos() else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged"));
    let painter = ui.ctx().layer_painter(layer);
    let font = FontId::proportional(15.0);
    let galley = painter.layout_no_wrap(text.to_owned(), font, theme::BRIGHT);
    let rect = Rect::from_min_size(at + vec2(14.0, 8.0), galley.size() + vec2(16.0, 8.0));
    painter.rect_filled(rect, theme::RADIUS, theme::SELECTED);
    painter.galley(rect.min + vec2(8.0, 4.0), galley, theme::BRIGHT);
}

/// Whether an entity has a component that is searched for.
fn is_one(language: Language, record: &EntityRecord, search: &str) -> bool {
    let mut kinds = record.components.iter().map(ComponentData::kind);
    // Almost all of them have a place.
    kinds.any(|kind| {
        kind != ComponentKind::Transform && texts::finds_component(language, search, kind.name())
    })
}

/// What an entity is, in the word that says the most about it.
fn tag(language: Language, record: &EntityRecord) -> &'static str {
    const TELLING: [ComponentKind; 10] = [
        ComponentKind::Walker,
        ComponentKind::Camera,
        ComponentKind::Sun,
        ComponentKind::Sky,
        ComponentKind::PointLight,
        ComponentKind::SpotLight,
        ComponentKind::LightVolume,
        ComponentKind::ReflectionProbe,
        ComponentKind::Model,
        ComponentKind::Shape,
    ];
    let known = TELLING
        .iter()
        .find(|&&kind| record.component(kind).is_some());
    // The rest, as in the file. An entity with only a place is a group.
    let other = record.components.iter().map(|data| data.kind());
    let other = other.filter(|&kind| kind != ComponentKind::Transform);
    known
        .copied()
        .or_else(|| other.into_iter().next())
        .map_or("", |kind| texts::component(language, kind.name()))
}

/// Points down when open, and right when closed.
pub fn triangle(center: Pos2, open: bool, color: Color32) -> Shape {
    let points = if open {
        [vec2(-4.5, -2.5), vec2(4.5, -2.5), vec2(0.0, 3.5)]
    } else {
        [vec2(-2.5, -4.5), vec2(3.5, 0.0), vec2(-2.5, 4.5)]
    };
    let points = points.map(|point| center + point).to_vec();
    Shape::convex_polygon(points, color, Stroke::NONE)
}
