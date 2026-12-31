//! The tree of entities, at the left.

use std::collections::{HashMap, HashSet};

use egui::{
    Align, Align2, Color32, Layout, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use quilha_engine::scene::{Command, ComponentData, ComponentKind, EntityRecord};

use super::dialogs::Dialog;
use super::icons::{self, Icon};
use super::library::DraggedClip;
use super::widgets::{self, Item};
use super::{Act, Pass, salted, theme, toolbar};
use crate::state::{Edit, Editor, TextPlace};
use crate::texts::{self, Language, fold, label, note};

const INDENT: f32 = 14.0;
const ROW: f32 = 26.0;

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
        // The word of the button would cover the title.
        let narrow = ui.available_width() < 210.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::S1;
            ui.add_space(theme::S1);
            ui.label(theme::title(label::HIERARCHY.get(language)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.options(ui, pass);
                let label = label::CREATE.get(language);
                let tip = Act::Create.tip(language);
                let create = if narrow {
                    widgets::icon_button(ui, Icon::Plus, &tip, true, false)
                } else {
                    widgets::wide_button(ui, Some(Icon::Plus), label, true, false, None)
                        .on_hover_text(&tip)
                };
                pass.mark(ui, "hierarchy/create", &create);
                if create.clicked() {
                    pass.acts.push(Act::Create);
                }
            });
        });
        let id = salted(&["hierarchy", "search"]);
        let hint = label::SEARCH.get(language);
        let width = ui.available_width();
        let mark = "hierarchy/search";
        widgets::search(ui, pass, mark, id, &mut self.search, hint, width);

        // The rows borrow the document, and what they do changes the pass.
        let records = pass.editor.document().entities().to_vec();
        let selection = pass.editor.selection().map(str::to_owned);
        let changed = selection != self.selection;
        if changed && let Some(entity) = &selection {
            self.open_parents(&records, entity);
        }
        self.selection.clone_from(&selection);

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let rows = self.rows(&records, language);
            if records.is_empty() {
                let text = note::EMPTY_HIERARCHY.get(language);
                nothing(ui, Icon::Scene, label::EMPTY_SCENE.get(language), text);
            } else if rows.is_empty() {
                nothing(ui, Icon::Search, note::NOTHING_FOUND.get(language), "");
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

    fn options(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        let tip = label::MORE.get(language);
        let button = widgets::icon_button(ui, Icon::More, tip, true, false);
        pass.mark(ui, "hierarchy/options", &button);
        toolbar::popup(&button, 220.0, |ui| {
            let item = Item::choice(label::KEEP_PLACE.get(language), self.keep_place);
            let response = item.show(ui, pass, "hierarchy/keep-place");
            if response
                .on_hover_text(note::KEEP_PLACE_HELP.get(language))
                .clicked()
            {
                self.keep_place = !self.keep_place;
            }
            ui.separator();
            self.fold(ui, pass, "hierarchy/options");
        });
    }

    /// Opens or closes all of the tree.
    fn fold(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, mark: &str) {
        let language = pass.language;
        let item = Item::new(Icon::OpenAll, label::OPEN_ALL.get(language));
        if item.show(ui, pass, &format!("{mark}/open-all")).clicked() {
            self.closed.clear();
        }
        let item = Item::new(Icon::CloseAll, label::CLOSE_ALL.get(language));
        if item.show(ui, pass, &format!("{mark}/close-all")).clicked() {
            let parents = pass.editor.document().entities().iter();
            self.closed = parents.filter_map(|record| record.parent.clone()).collect();
        }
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
        let Row { record, depth, .. } = *row;
        let id = record.id.as_str();
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
        let response = ui.interact(rect, salted(&["row", id]), Sense::click_and_drag());
        pass.mark(ui, &format!("hierarchy/{id}"), &response);

        let left = rect.left() + 3.0 + INDENT * depth as f32;
        let arrow = Rect::from_min_size(pos2(left, rect.top()), vec2(16.0, rect.height()));
        let name = Rect::from_min_max(pos2(arrow.right() + 23.0, rect.top()), rect.max);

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
        } else if response.hovered() || response.context_menu_opened() {
            theme::BUTTON
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
        // From each parent down to what is below it.
        for level in 0..depth {
            let x = rect.left() + 11.0 + INDENT * level as f32;
            let x = (x * ui.pixels_per_point()).round() / ui.pixels_per_point() + 0.5;
            let stroke = Stroke::new(1.0, theme::EDGE);
            ui.painter().vline(x, rect.y_range(), stroke);
        }

        if row.has_children {
            let toggle = ui.interact(arrow, salted(&["open", id]), Sense::click());
            pass.mark(ui, &format!("hierarchy/{id}/open"), &toggle);
            let open = !self.closed.contains(id) || !self.search.trim().is_empty();
            let color = if toggle.hovered() {
                theme::BRIGHT
            } else {
                theme::WEAK
            };
            let icon = if open { Icon::Down } else { Icon::Right };
            icons::paint(ui.painter(), icon, arrow.center(), 16.0, color);
            if toggle.clicked() && !self.closed.remove(id) {
                self.closed.insert(id.to_owned());
            }
        }

        let ((icon, color), others) = icons::of_entity(record);
        let at = pos2(arrow.right() + 10.0, rect.center().y);
        icons::paint(ui.painter(), icon, at, 16.0, color);
        // What else it has, at the other end.
        const MOST: usize = 3;
        let mut right = rect.right() - 6.0;
        if rect.width() - (name.left() - rect.left()) > 120.0 {
            for &kind in others.iter().take(MOST).rev() {
                let (icon, _) = icons::of_component(kind);
                let color = if selected { theme::WEAK } else { theme::FAINT };
                let at = pos2(right - 7.0, rect.center().y);
                icons::paint(ui.painter(), icon, at, 14.0, color);
                right -= 17.0;
            }
        }
        let place = Rect::from_min_max(name.min, pos2(right - 4.0, rect.bottom()));
        let color = if selected { theme::BRIGHT } else { theme::TEXT };
        widgets::line(ui, place, &record.name, theme::font(theme::BODY), color);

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
        if egui::DragAndDrop::has_payload_of_type::<DraggedClip>(ui.ctx()) {
            // To take a payload of another kind would lose it.
            if response.contains_pointer() {
                let stroke = Stroke::new(1.5, theme::ACCENT);
                ui.painter()
                    .rect_stroke(response.rect, theme::RADIUS, stroke, StrokeKind::Inside);
            }
            if let Some(clip) = response.dnd_release_payload::<DraggedClip>() {
                pass.edits.push(Edit::PlayClip {
                    entity: record.id.clone(),
                    file: clip.file.clone(),
                    clip: clip.clip.clone(),
                });
            }
            return;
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
        if egui::DragAndDrop::has_payload_of_type::<DraggedClip>(ui.ctx()) {
            return;
        }
        if response.dnd_hover_payload::<Dragged>().is_some() {
            let stroke = Stroke::new(1.5, theme::ACCENT);
            ui.painter()
                .rect_stroke(rect, theme::RADIUS, stroke, StrokeKind::Inside);
            let font = theme::font(theme::BODY);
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
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 1.0;
        let id = &record.id;
        let item = Item::new(Icon::Plus, label::CREATE_BELOW.get(language));
        if item.show(ui, pass, "menu/create").clicked() {
            *dialog = Some(Dialog::create(Some(id.clone())));
        }
        ui.separator();
        // The right click already selected it.
        for (name, icon, label, act) in [
            ("frame", Icon::Frame, label::FRAME, Act::Frame),
            ("rename", Icon::Rename, label::RENAME, Act::Rename),
            (
                "duplicate",
                Icon::Duplicate,
                label::DUPLICATE,
                Act::Duplicate,
            ),
        ] {
            toolbar::act_item(ui, pass, &format!("menu/{name}"), icon, label, act);
        }
        let item = Item {
            enabled: record.parent.is_some(),
            ..Item::new(Icon::ToRoot, label::TO_ROOT.get(language))
        };
        if item.show(ui, pass, "menu/to-root").clicked() {
            self.reparent(pass, id, None);
        }
        ui.separator();
        self.fold(ui, pass, "menu");
        ui.separator();
        let act = Act::Delete;
        toolbar::act_item(ui, pass, "menu/delete", Icon::Delete, label::DELETE, act);
    }
}

/// Instead of a list that has nothing.
pub fn nothing(ui: &mut Ui, icon: Icon, title: &str, text: &str) {
    ui.add_space(theme::S5);
    ui.vertical_centered(|ui| {
        icons::show(ui, icon, 28.0, theme::FAINT);
        ui.add_space(theme::S1);
        ui.label(egui::RichText::new(title).color(theme::TEXT));
        if !text.is_empty() {
            // More than there is would push the edge of the panel.
            ui.set_max_width((ui.available_width() - 2.0 * theme::S4).min(360.0));
            ui.add(egui::Label::new(theme::small(text)).wrap());
        }
    });
    ui.add_space(theme::S3);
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
    let font = theme::font(theme::BODY);
    let galley = painter.layout_no_wrap(text.to_owned(), font, theme::BRIGHT);
    let rect = Rect::from_min_size(at + vec2(14.0, 8.0), galley.size() + vec2(16.0, 8.0));
    painter.rect_filled(rect, theme::RADIUS, theme::MAIN);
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
