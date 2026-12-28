//! The components of the selection, at the right.
//!
//! Every control comes from [`schema`], so a component made later can be edited
//! without a change here. Only two fields get a list of what fits in them:
//! `Model.path` and `Animation.clip`.

use egui::{
    Align, Button, ComboBox, Layout, Popup, PopupCloseBehavior, RichText, ScrollArea, Ui, vec2,
};
use quilha_engine::AssetKind;
use quilha_engine::scene::{
    Command, ComponentData, ComponentKind, EntityRecord, FieldSchema, FieldValue, Model, schema,
};

use super::assets::Assets;
use super::widgets::{self, Change, Number};
use super::{Pass, name_of, salted, theme};
use crate::pt;
use crate::state::{Edit, Editor, Level, TextPlace};

/// Of the names of fields. The values take the rest.
const LABELS: f32 = 122.0;
/// Of the rows, to start under the names of the components.
const INDENT: egui::Margin = egui::Margin {
    left: 8,
    right: 0,
    top: 2,
    bottom: 8,
};

#[derive(Default)]
pub struct Inspector {
    /// The list of components to add shows the models instead.
    choosing_model: bool,
}

/// A component of the selection.
struct Section<'a> {
    entity: &'a str,
    data: &'a ComponentData,
    /// `inspector/` and the name of the component.
    mark: String,
}

impl Inspector {
    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        ui.horizontal(|ui| {
            ui.set_min_height(theme::ROW);
            ui.label(theme::title(pt::label::INSPECTOR));
        });
        let selected = pass.editor.selection();
        let record = selected.and_then(|id| pass.editor.document().entity(id));
        let Some(record) = record.cloned() else {
            ui.add_space(4.0);
            ui.label(pt::label::NO_SELECTION);
            ui.weak(pt::text::PICK_SOMETHING);
            return;
        };
        ScrollArea::vertical()
            .id_salt(&record.id)
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(INDENT)
                    .show(ui, |ui| head(ui, pass, &record));
                ui.add_space(4.0);
                for &kind in ComponentKind::ALL {
                    // As shown now, which may be a draft.
                    if let Some(data) = pass.editor.component(&record.id, kind).cloned() {
                        let section = Section {
                            entity: &record.id,
                            data: &data,
                            mark: format!("inspector/{kind}"),
                        };
                        section.show(ui, pass, assets);
                    }
                }
                ui.add_space(4.0);
                self.add(ui, pass, assets, &record);
                ui.add_space(24.0);
            });
    }

    fn add(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, record: &EntityRecord) {
        let width = ui.available_width();
        let button = Button::new(pt::label::ADD_COMPONENT).min_size(theme::field(width));
        let response = ui.add(button);
        pass.mark(ui, "inspector/add", &response);
        if response.clicked() {
            self.choosing_model = false;
        }
        Popup::from_toggle_button_response(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((width - 14.0).max(300.0));
                if self.choosing_model {
                    if ui.button(pt::label::BACK).clicked() {
                        self.choosing_model = false;
                    }
                    ui.label(pt::label::CHOOSE_MODEL);
                    let model = choose_model(ui, pass, assets, "inspector/add/model");
                    if let Some(path) = model {
                        let component = ComponentData::Model(Model { path });
                        set(pass, &record.id, component);
                        ui.close();
                    }
                    return;
                }
                ScrollArea::vertical().max_height(460.0).show(ui, |ui| {
                    for &kind in ComponentKind::ALL {
                        if record.component(kind).is_none() {
                            self.offer(ui, pass, record, kind);
                        }
                    }
                });
            });
    }

    fn offer(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        record: &EntityRecord,
        kind: ComponentKind,
    ) {
        let data = kind.default_data();
        let is_model = kind == ComponentKind::Model;
        let refused = match pass.editor.document().check_component(&record.id, &data) {
            // It has no default: there is a list to choose from.
            Err(errors) if !is_model => Some(errors),
            _ => None,
        };
        let schema = schema(kind);
        let mut text = egui::text::LayoutJob::default();
        let line = |size: f32, color| egui::TextFormat {
            color,
            ..egui::TextFormat::simple(egui::FontId::proportional(size), color)
        };
        text.append(kind.name(), 0.0, line(15.0, theme::BRIGHT));
        text.append("\n", 0.0, line(15.0, theme::TEXT));
        text.append(pt::component(&schema), 0.0, line(13.0, theme::WEAK));
        let button = Button::new(text)
            .wrap()
            .fill(egui::Color32::TRANSPARENT)
            .min_size(vec2(ui.available_width(), 0.0));
        let mut response = ui.add_enabled(refused.is_none(), button);
        if let Some(errors) = &refused {
            let problems = errors.0.iter().map(|error| pt::problem(&error.problem));
            let problems: Vec<String> = problems.collect();
            response = response.on_disabled_hover_text(problems.join("\n"));
        }
        pass.mark(ui, &format!("inspector/add/{kind}"), &response);
        if response.clicked() {
            if is_model {
                self.choosing_model = true;
            } else {
                set(pass, &record.id, data);
                ui.close();
            }
        }
    }
}

/// Name, id and parent.
fn head(ui: &mut Ui, pass: &mut Pass<'_>, record: &EntityRecord) {
    let id = &record.id;
    row(ui, pt::label::NAME, "", |ui| {
        let width = ui.available_width();
        let field = salted(&["name", id]);
        let place = (id.as_str(), TextPlace::Name);
        let response = widgets::text(ui, pass, field, place, &record.name, "", width);
        pass.mark(ui, "inspector/name", &response);
    });
    refused(ui, pass, "inspector/name", id, TextPlace::Name);
    row(ui, pt::label::ID, pt::text::ID_FIXED, |ui| {
        let text = RichText::new(id).color(theme::WEAK);
        let label = egui::Label::new(text).truncate().selectable(true);
        let response = ui.add(label);
        pass.mark(ui, "inspector/id", &response);
    });
    row(ui, pt::label::PARENT, "", |ui| {
        let parent = record.parent.as_deref();
        let width = ui.available_width();
        if let Some(parent) = choose_parent(ui, pass, "inspector/parent", parent, Some(id), width) {
            pass.command(Command::Reparent {
                entity: id.clone(),
                parent,
                keep_place: true,
            });
        }
    });
}

/// A list of the entities, without `child` and what is below it. Returns another
/// choice than `parent`.
pub fn choose_parent(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    parent: Option<&str>,
    child: Option<&str>,
    width: f32,
) -> Option<Option<String>> {
    let editor = &pass.editor;
    let mut below = std::collections::HashSet::new();
    let mut choices: Vec<(String, String)> = Vec::new();
    for record in editor.document().entities() {
        let inside = record
            .parent
            .as_deref()
            .is_some_and(|id| below.contains(id));
        if Some(record.id.as_str()) == child || inside {
            below.insert(record.id.as_str());
        } else {
            choices.push((record.id.clone(), record.name.clone()));
        }
    }
    let now = parent.map_or(pt::label::NO_PARENT, |id| name_of(editor, id));
    let mut chosen = None;
    let combo = ComboBox::from_id_salt(mark)
        .selected_text(now.to_owned())
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            let none = ui.selectable_label(parent.is_none(), pt::label::NO_PARENT);
            pass.mark(ui, &format!("{mark}/none"), &none);
            if none.clicked() {
                chosen = Some(None);
            }
            for (id, name) in choices {
                let label = if name.to_lowercase() == id {
                    name
                } else {
                    format!("{name}  ({id})")
                };
                let choice = ui.selectable_label(parent == Some(id.as_str()), label);
                pass.mark(ui, &format!("{mark}/{id}"), &choice);
                if choice.clicked() {
                    chosen = Some(Some(id));
                }
            }
        });
    pass.mark(ui, mark, &combo.response);
    chosen.filter(|chosen| chosen.as_deref() != parent)
}

/// A name at the left and its control at the right, in the same columns
/// everywhere.
fn row(ui: &mut Ui, label: &str, tip: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let size = vec2(LABELS, theme::ROW);
        let layout = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            let text = RichText::new(label).color(theme::WEAK);
            let name = ui.add(egui::Label::new(text).truncate());
            if !tip.is_empty() {
                name.on_hover_text(tip);
            }
        });
        control(ui);
    });
}

fn wrong(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, text: &str) {
    let text = RichText::new(text).size(13.0).color(theme::ERROR);
    let response = ui.add(egui::Label::new(text).wrap());
    pass.mark(ui, &format!("{mark}/error"), &response);
}

/// Why a text was refused, and the way out of it.
fn refused(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, entity: &str, place: TextPlace) {
    let typed = pass.editor.typed();
    let typed = typed.filter(|typed| typed.entity == entity && typed.place == place);
    let Some(errors) = typed.and_then(|typed| typed.problems.as_ref()) else {
        return;
    };
    let problems = errors.0.iter().map(|error| pt::problem(&error.problem));
    let mut lines: Vec<String> = problems.collect();
    lines.push(pt::text::REFUSED_HELP.to_owned());
    wrong(ui, pass, mark, &lines.join("\n"));
}

fn set(pass: &mut Pass<'_>, entity: &str, component: ComponentData) {
    pass.command(Command::SetComponent {
        entity: entity.to_owned(),
        component,
    });
}

impl Section<'_> {
    fn show(&self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let kind = self.data.kind();
        let schema = schema(kind);
        let id = salted(&["section", schema.name]);
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
        let frame = egui::Frame::new()
            .fill(theme::RAISED)
            .corner_radius(theme::RADIUS)
            .inner_margin(egui::Margin::symmetric(8, 3));
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                let size = vec2((ui.available_width() - 30.0).max(40.0), 24.0);
                let (rect, toggle) = ui.allocate_exact_size(size, egui::Sense::click());
                let hot = toggle.hovered();
                let color = if hot { theme::BRIGHT } else { theme::WEAK };
                let arrow = rect.left_center() + vec2(8.0, 0.0);
                let open = state.is_open();
                ui.painter()
                    .add(super::hierarchy::triangle(arrow, open, color));
                ui.painter().text(
                    rect.left_center() + vec2(24.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    schema.name,
                    egui::FontId::proportional(16.0),
                    theme::BRIGHT,
                );
                let toggle = toggle.on_hover_text(pt::component(&schema));
                pass.mark(ui, &self.mark, &toggle);
                if toggle.clicked() {
                    state.toggle(ui);
                }
                let remove = widgets::cross(ui).on_hover_text(pt::remove_component(schema.name));
                pass.mark(ui, &format!("{}/remove", self.mark), &remove);
                if remove.clicked() {
                    pass.command(Command::RemoveComponent {
                        entity: self.entity.to_owned(),
                        component: kind,
                    });
                }
            });
        });
        state.store(ui.ctx());
        for text in problems(pass.editor, self.entity, kind, None) {
            wrong(ui, pass, &self.mark, &text);
        }
        if !state.is_open() {
            return;
        }
        egui::Frame::new().inner_margin(INDENT).show(ui, |ui| {
            if !schema.variants.is_empty() {
                self.variants(ui, pass, &schema);
            } else if schema.fields.is_empty() {
                ui.weak(pt::component(&schema));
            }
            for field in &schema.fields {
                self.field(ui, pass, assets, field);
            }
        });
    }

    fn variants(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        schema: &quilha_engine::scene::ComponentSchema,
    ) {
        let now = self.data.variant().unwrap_or_default();
        row(ui, pt::label::KIND, pt::component(schema), |ui| {
            let mark = format!("{}/variant", self.mark);
            let mut chosen = None;
            let combo = ComboBox::from_id_salt(&mark)
                .selected_text(now)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for variant in &schema.variants {
                        let choice = ui
                            .selectable_label(variant.name == now, variant.name)
                            .on_hover_text(pt::variant(schema.name, variant));
                        pass.mark(ui, &format!("{mark}/{}", variant.name), &choice);
                        if choice.clicked() {
                            chosen = Some(variant.name);
                        }
                    }
                });
            pass.mark(ui, &mark, &combo.response);
            let mut data = self.data.clone();
            if let Some(name) = chosen.filter(|&name| name != now)
                && data.set_variant(name).is_ok()
            {
                set(pass, self.entity, data);
            }
        });
    }

    fn field(&self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, field: &FieldSchema) {
        let kind = self.data.kind();
        let Some(value) = self.data.field(field.name) else {
            return;
        };
        let mark = format!("{}/{}", self.mark, field.name);
        let problems = problems(pass.editor, self.entity, kind, Some(field.name));
        let bad = !problems.is_empty();
        row(ui, field.name, &tip(kind, field), |ui| match value {
            FieldValue::Number(value) => {
                let width = ui.available_width();
                let changes = self.number(ui, pass, &mark, field, value, width, None, bad);
                for change in changes {
                    self.change(pass, field.name, change, FieldValue::Number);
                }
            }
            FieldValue::Bool(value) => {
                let mut value = value;
                let response = ui.checkbox(&mut value, "");
                pass.mark(ui, &mark, &response);
                if response.changed() {
                    self.put(pass, field.name, FieldValue::Bool(value));
                }
            }
            FieldValue::Vec3(value) => self.vec3(ui, pass, &mark, field, value, bad),
            FieldValue::Text(value) => self.text(ui, pass, assets, &mark, field, &value),
        });
        let place = TextPlace::Field(kind, field.name);
        if widgets::typed(pass, self.entity, place, "").1 {
            return refused(ui, pass, &mark, self.entity, place);
        }
        for text in &problems {
            wrong(ui, pass, &mark, text);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "all of it is about one control")]
    fn number(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        mark: &str,
        field: &FieldSchema,
        value: f32,
        width: f32,
        tint: Option<egui::Color32>,
        wrong: bool,
    ) -> Vec<Change<f32>> {
        let number = Number {
            id: salted(&[self.entity, mark]),
            value,
            limits: [field.min, field.max],
            tint,
            unit: "",
            wrong,
        };
        let (response, changes) = number.show(ui, width);
        pass.mark(ui, mark, &response);
        changes
    }

    fn vec3(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        mark: &str,
        field: &FieldSchema,
        value: [f32; 3],
        bad: bool,
    ) {
        ui.spacing_mut().item_spacing.x = 5.0;
        if field.color {
            let limits = [field.min, field.max];
            let id = salted(&[self.entity, mark]);
            for change in widgets::color(ui, pass, mark, id, value, limits) {
                self.change(pass, field.name, change, FieldValue::Vec3);
            }
        }
        let names = if field.color {
            ["r", "g", "b"]
        } else {
            ["x", "y", "z"]
        };
        let mut left = ui.available_width() - 2.0 * ui.spacing().item_spacing.x;
        for (axis, name) in names.into_iter().enumerate() {
            let width = (left / (3 - axis) as f32).floor();
            left -= width;
            let mark = format!("{mark}/{name}");
            let tint = Some(theme::AXES[axis]);
            for change in self.number(ui, pass, &mark, field, value[axis], width, tint, bad) {
                self.change(pass, field.name, change, |number| {
                    let mut value = value;
                    value[axis] = number;
                    FieldValue::Vec3(value)
                });
            }
        }
    }

    fn text(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        assets: &Assets,
        mark: &str,
        field: &FieldSchema,
        value: &str,
    ) {
        let kind = self.data.kind();
        let is_model = kind == ComponentKind::Model && field.name == "path";
        let is_clip = kind == ComponentKind::Animation && field.name == "clip";
        let list = if is_model || is_clip { 92.0 } else { 0.0 };
        let hint = if is_clip { pt::label::FIRST_CLIP } else { "" };
        let id = salted(&[self.entity, mark]);
        let width = ui.available_width() - list;
        let place = TextPlace::Field(kind, field.name);
        let response = widgets::text(ui, pass, id, (self.entity, place), value, hint, width);
        let response = if value.is_empty() {
            response
        } else {
            response.on_hover_text(value)
        };
        pass.mark(ui, mark, &response);
        let mut chosen = None;
        if is_model || is_clip {
            let button = Button::new(pt::label::CHOOSE).min_size(theme::field(84.0));
            let button = ui.add(button);
            let list = format!("{mark}/list");
            pass.mark(ui, &list, &button);
            Popup::menu(&button).show(|ui| {
                let found = if is_model {
                    ui.set_width(380.0);
                    choose_model(ui, pass, assets, &list)
                } else {
                    self.choose_clip(ui, pass, &list, value)
                };
                chosen = found;
            });
        }
        if chosen.is_some() && pass.editor.typed().is_some() {
            // It takes the place of what was typed.
            pass.edits.push(Edit::Cancel);
        }
        if let Some(text) = chosen.filter(|text| text != value) {
            self.put(pass, field.name, FieldValue::Text(text));
        }
    }

    fn choose_clip(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        mark: &str,
        value: &str,
    ) -> Option<String> {
        let mut chosen = None;
        let mut clips = pass.editor.preview().clip_names(self.entity);
        clips.insert(0, String::new());
        for clip in clips {
            let label = match clip.as_str() {
                "" => pt::label::FIRST_CLIP,
                name => name,
            };
            let response = ui.selectable_label(clip == value, label);
            pass.mark(ui, &format!("{mark}/{clip}"), &response);
            if response.clicked() {
                chosen = Some(clip);
            }
        }
        chosen
    }

    /// Shows a value that is not decided yet, or settles the one that is shown.
    fn change<T>(
        &self,
        pass: &mut Pass<'_>,
        field: &str,
        change: Change<T>,
        value: impl FnOnce(T) -> FieldValue,
    ) {
        match change {
            Change::Show(shown) => {
                let mut component = self.data.clone();
                if component.set_field(field, value(shown)).is_ok() {
                    pass.edits.push(Edit::Draft {
                        entity: self.entity.to_owned(),
                        component,
                    });
                }
            }
            Change::Keep => pass.edits.push(Edit::Commit),
            // Without a draft it would answer a question instead.
            Change::Drop if pass.editor.draft().is_some() => pass.edits.push(Edit::Cancel),
            Change::Drop => {}
        }
    }

    fn put(&self, pass: &mut Pass<'_>, field: &str, value: FieldValue) {
        let mut component = self.data.clone();
        if component.set_field(field, value).is_ok() {
            set(pass, self.entity, component);
        }
    }
}

/// The models of the project. Returns the path that one has in the scene.
fn choose_model(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, mark: &str) -> Option<String> {
    let mut chosen = None;
    let Some(scene) = pass.editor.document().path().map(std::path::Path::to_owned) else {
        ui.label(pt::text::MODEL_NEEDS_FILE);
        return None;
    };
    let models = assets.of(AssetKind::Model);
    if models.is_empty() {
        ui.label(pt::text::NOTHING_TO_CHOOSE);
    }
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        for model in models {
            let path = pass.editor.project().model_path(&scene, &model.path);
            let button = Button::selectable(false, model.path.as_str())
                .truncate()
                .min_size(theme::field(ui.available_width()));
            let mut response = ui.add_enabled(path.is_ok(), button);
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(pt::project_error(error));
            }
            pass.mark(ui, &format!("{mark}/{}", model.path), &response);
            if response.clicked() {
                chosen = path.ok();
            }
        }
    });
    chosen
}

/// What is wrong with a component, or with one of its fields: with what is being
/// changed, or else with the last change, which was refused.
fn problems(
    editor: &Editor,
    entity: &str,
    kind: ComponentKind,
    field: Option<&str>,
) -> Vec<String> {
    let of_draft = editor
        .draft()
        .filter(|draft| draft.entity == entity && draft.component.kind() == kind);
    if let Some(draft) = of_draft {
        let errors = draft.problems.iter().flat_map(|errors| &errors.0);
        return errors
            .filter(|error| match pt::field_of(&error.problem) {
                Some((about, at)) => about == kind && at == field,
                // Shown with the component that causes it.
                None => field.is_none(),
            })
            .map(|error| pt::problem(&error.problem))
            .collect();
    }
    let notices = editor.notices().iter().filter(|notice| {
        notice.level == Level::Error
            && notice.entity.as_deref() == Some(entity)
            && notice
                .field
                .is_some_and(|(about, at)| about == kind && at == field)
    });
    notices
        .map(|notice| {
            // The entity is the one in sight.
            let (_, text) = notice.text.split_once("\": ").unwrap_or(("", &notice.text));
            text.to_owned()
        })
        .collect()
}

fn tip(kind: ComponentKind, field: &FieldSchema) -> String {
    let text = pt::field(kind.name(), field).to_owned();
    let shown = widgets::shown;
    match (field.min, field.max) {
        (Some(min), Some(max)) => format!("{text}\n{}", pt::limits(&shown(min), &shown(max))),
        _ => text,
    }
}
