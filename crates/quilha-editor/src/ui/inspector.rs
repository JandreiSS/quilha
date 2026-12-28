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
    Command, ComponentData, ComponentKind, ComponentSchema, EntityRecord, FieldSchema, FieldValue,
    Model, schema,
};

use super::assets::Assets;
use super::widgets::{self, Change, Number};
use super::{Pass, name_of, salted, theme};
use crate::state::{Edit, Editor, Level, TextPlace};
use crate::texts::{self, Language, label, note};

/// Of the names of fields. The values take the rest.
const LABELS: f32 = 132.0;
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
    /// Shows only the components and the fields with this in their names.
    search: String,
    /// The same, in the list of components to add.
    search_new: String,
    /// The field of `search_new` had the focus once.
    searching: bool,
}

/// A component of the selection.
struct Section<'a> {
    entity: &'a str,
    data: &'a ComponentData,
    /// `inspector/` and the name of the component.
    mark: String,
    /// The fields to show, if not all of them.
    search: Option<&'a str>,
}

impl Inspector {
    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let language = pass.language;
        ui.horizontal(|ui| {
            ui.set_min_height(theme::ROW);
            ui.label(theme::title(label::INSPECTOR.get(language)));
        });
        let selected = pass.editor.selection();
        let record = selected.and_then(|id| pass.editor.document().entity(id));
        let Some(record) = record.cloned() else {
            ui.add_space(4.0);
            ui.label(label::NO_SELECTION.get(language));
            ui.weak(note::PICK_SOMETHING.get(language));
            return;
        };
        let search = widgets::field(&mut self.search, salted(&["inspector", "search"]))
            .hint_text(label::SEARCH_FIELD.get(language))
            .desired_width(f32::INFINITY);
        let search = ui.add(search);
        pass.mark(ui, "inspector/search", &search);
        ui.add_space(2.0);
        ScrollArea::vertical()
            .id_salt(&record.id)
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(INDENT)
                    .show(ui, |ui| head(ui, pass, &record));
                ui.add_space(4.0);
                let search = self.search.trim();
                let mut found = false;
                for &kind in ComponentKind::ALL {
                    // As shown now, which may be a draft.
                    if let Some(data) = pass.editor.component(&record.id, kind).cloned() {
                        // By its own name, a component is shown whole.
                        let whole = texts::finds_component(language, search, kind.name());
                        if !whole && !has_field(language, search, kind) {
                            continue;
                        }
                        found = true;
                        let section = Section {
                            entity: &record.id,
                            data: &data,
                            mark: format!("inspector/{kind}"),
                            search: (!whole).then_some(search),
                        };
                        section.show(ui, pass, assets);
                    }
                }
                if !found && !search.is_empty() {
                    ui.weak(note::NOTHING_FOUND.get(language));
                }
                ui.add_space(4.0);
                self.add(ui, pass, assets, &record);
                ui.add_space(24.0);
            });
    }

    fn add(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, record: &EntityRecord) {
        let language = pass.language;
        let width = ui.available_width();
        let button = Button::new(label::ADD_COMPONENT.get(language)).min_size(theme::field(width));
        let response = ui.add(button);
        pass.mark(ui, "inspector/add", &response);
        if response.clicked() {
            self.choosing_model = false;
            self.search_new.clear();
            self.searching = false;
        }
        Popup::from_toggle_button_response(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((width - 14.0).max(300.0));
                if self.choosing_model {
                    if ui.button(label::BACK.get(language)).clicked() {
                        self.choosing_model = false;
                    }
                    ui.label(label::CHOOSE_MODEL.get(language));
                    let model = choose_model(ui, pass, assets, "inspector/add/model");
                    if let Some(path) = model {
                        let component = ComponentData::Model(Model { path });
                        set(pass, &record.id, component);
                        ui.close();
                    }
                    return;
                }
                self.search_component(ui, pass);
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    let mut found = false;
                    for &kind in ComponentKind::ALL {
                        if record.component(kind).is_none()
                            && texts::finds_component(language, &self.search_new, kind.name())
                        {
                            found = true;
                            self.offer(ui, pass, record, kind);
                        }
                    }
                    if !found {
                        ui.weak(note::NOTHING_FOUND.get(language));
                    }
                });
            });
    }

    fn search_component(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let id = salted(&["inspector", "add", "search"]);
        if !self.searching {
            // The click that opened the list takes the focus away.
            self.searching = ui.is_enabled() && !ui.input(|input| input.pointer.any_click());
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let search = widgets::field(&mut self.search_new, id)
            .hint_text(label::SEARCH_COMPONENT.get(pass.language))
            .desired_width(f32::INFINITY);
        let search = ui.add(search);
        pass.mark(ui, "inspector/add/search", &search);
    }

    fn offer(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        record: &EntityRecord,
        kind: ComponentKind,
    ) {
        let language = pass.language;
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
        text.append(
            texts::component(language, kind.name()),
            0.0,
            line(15.0, theme::BRIGHT),
        );
        text.append("\n", 0.0, line(15.0, theme::TEXT));
        text.append(
            &texts::about_component(language, &schema),
            0.0,
            line(13.0, theme::WEAK),
        );
        let button = Button::new(text)
            .wrap()
            .fill(egui::Color32::TRANSPARENT)
            .min_size(vec2(ui.available_width(), 0.0));
        let mut response = ui.add_enabled(refused.is_none(), button);
        if let Some(errors) = &refused {
            let problems = errors
                .0
                .iter()
                .map(|error| texts::problem(language, &error.problem));
            let problems: Vec<String> = problems.collect();
            response = response.on_disabled_hover_text(problems.join("\n"));
        } else {
            response = response.on_hover_text(texts::technical(language, kind.name()));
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
    let language = pass.language;
    let id = &record.id;
    row(ui, label::NAME.get(language), "", |ui| {
        let width = ui.available_width();
        let field = salted(&["name", id]);
        let place = (id.as_str(), TextPlace::Name);
        let response = widgets::text(ui, pass, field, place, &record.name, "", width);
        pass.mark(ui, "inspector/name", &response);
    });
    refused(ui, pass, "inspector/name", id, TextPlace::Name);
    row(
        ui,
        label::ID.get(language),
        note::ID_FIXED.get(language),
        |ui| {
            let text = RichText::new(id).color(theme::WEAK);
            let label = egui::Label::new(text).truncate().selectable(true);
            let response = ui.add(label);
            pass.mark(ui, "inspector/id", &response);
        },
    );
    row(ui, label::PARENT.get(language), "", |ui| {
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
    let language = pass.language;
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
    let now = parent.map_or(label::NO_PARENT.get(language), |id| name_of(editor, id));
    let mut chosen = None;
    let combo = ComboBox::from_id_salt(mark)
        .selected_text(now.to_owned())
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            let none = ui.selectable_label(parent.is_none(), label::NO_PARENT.get(language));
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
    let language = pass.language;
    let typed = pass.editor.typed();
    let typed = typed.filter(|typed| typed.entity == entity && typed.place == place);
    let Some(errors) = typed.and_then(|typed| typed.problems.as_ref()) else {
        return;
    };
    let problems = errors
        .0
        .iter()
        .map(|error| texts::problem(language, &error.problem));
    let mut lines: Vec<String> = problems.collect();
    lines.push(note::REFUSED_HELP.get(language).to_owned());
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
        let language = pass.language;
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
                    texts::component(language, schema.name),
                    egui::FontId::proportional(16.0),
                    theme::BRIGHT,
                );
                let toggle = toggle.on_hover_text(about(language, &schema));
                pass.mark(ui, &self.mark, &toggle);
                if toggle.clicked() {
                    state.toggle(ui);
                }
                let remove = widgets::cross(ui).on_hover_text(texts::remove_component(
                    language,
                    texts::component(language, schema.name),
                ));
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
        for text in problems(language, pass.editor, self.entity, kind, None) {
            wrong(ui, pass, &self.mark, &text);
        }
        // What was searched for is always in sight.
        if !state.is_open() && self.search.is_none() {
            return;
        }
        egui::Frame::new().inner_margin(INDENT).show(ui, |ui| {
            if !schema.variants.is_empty() {
                self.variants(ui, pass, &schema);
            } else if schema.fields.is_empty() {
                ui.weak(texts::about_component(language, &schema));
            }
            for field in &schema.fields {
                if self.search.is_some_and(|search| {
                    !texts::finds_field(language, search, kind.name(), field.name)
                }) {
                    continue;
                }
                self.field(ui, pass, assets, field);
            }
        });
    }

    fn variants(&self, ui: &mut Ui, pass: &mut Pass<'_>, schema: &ComponentSchema) {
        let language = pass.language;
        let now = self.data.variant().unwrap_or_default();
        row(
            ui,
            label::KIND.get(language),
            &about(language, schema),
            |ui| {
                let mark = format!("{}/variant", self.mark);
                let mut chosen = None;
                let combo = ComboBox::from_id_salt(&mark)
                    .selected_text(texts::variant(language, schema.name, now))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for variant in &schema.variants {
                            let name = texts::variant(language, schema.name, variant.name);
                            let technical = format!("{}({})", schema.name, variant.name);
                            let choice = ui
                                .selectable_label(variant.name == now, name)
                                .on_hover_text(format!(
                                    "{}\n{}",
                                    texts::about_variant(language, schema.name, variant),
                                    texts::technical(language, &technical)
                                ));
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
            },
        );
    }

    fn field(&self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, field: &FieldSchema) {
        let language = pass.language;
        let kind = self.data.kind();
        let Some(value) = self.data.field(field.name) else {
            return;
        };
        let mark = format!("{}/{}", self.mark, field.name);
        let problems = problems(language, pass.editor, self.entity, kind, Some(field.name));
        let bad = !problems.is_empty();
        let name = caption(language, kind.name(), field);
        row(ui, &name, &tip(language, kind, field), |ui| match value {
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
            unit: if tint.is_none() {
                texts::unit(self.data.kind().name(), field.name)
            } else {
                ""
            },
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
        let language = pass.language;
        let kind = self.data.kind();
        let is_model = kind == ComponentKind::Model && field.name == "path";
        let is_clip = kind == ComponentKind::Animation && field.name == "clip";
        let list = if is_model || is_clip { 92.0 } else { 0.0 };
        let hint = if is_clip {
            label::FIRST_CLIP.get(language)
        } else {
            ""
        };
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
            let button = Button::new(label::CHOOSE.get(language)).min_size(theme::field(84.0));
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
        let language = pass.language;
        let mut chosen = None;
        let mut clips = pass.editor.preview().clip_names(self.entity);
        clips.insert(0, String::new());
        for clip in clips {
            let label = match clip.as_str() {
                "" => label::FIRST_CLIP.get(language),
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
    let language = pass.language;
    let mut chosen = None;
    let Some(scene) = pass.editor.document().path().map(std::path::Path::to_owned) else {
        ui.label(note::MODEL_NEEDS_FILE.get(language));
        return None;
    };
    let models = assets.of(AssetKind::Model);
    if models.is_empty() {
        ui.label(note::NOTHING_TO_CHOOSE.get(language));
    }
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        for model in models {
            let path = pass.editor.project().model_path(&scene, &model.path);
            let button = Button::selectable(false, model.path.as_str())
                .truncate()
                .min_size(theme::field(ui.available_width()));
            let mut response = ui.add_enabled(path.is_ok(), button);
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(texts::project_error(language, error));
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
    language: Language,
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
            .filter(|error| match texts::field_of(&error.problem) {
                Some((about, at)) => about == kind && at == field,
                // Shown with the component that causes it.
                None => field.is_none(),
            })
            .map(|error| texts::problem(language, &error.problem))
            .collect();
    }
    let notices = editor
        .notices()
        .iter()
        .filter(|notice| notice.level == Level::Error && notice.entity.as_deref() == Some(entity));
    let refused = notices.filter_map(|notice| notice.problem.as_ref());
    refused
        .filter(|problem| texts::field_of(problem) == Some((kind, field)))
        .map(|problem| texts::problem(language, problem))
        .collect()
}

/// Whether a component has a field that is searched for.
fn has_field(language: Language, search: &str, kind: ComponentKind) -> bool {
    let schema = schema(kind);
    let mut fields = schema.fields.iter();
    fields.any(|field| texts::finds_field(language, search, kind.name(), field.name))
}

fn about(language: Language, schema: &ComponentSchema) -> String {
    let about = texts::about_component(language, schema);
    format!("{about}\n{}", texts::technical(language, schema.name))
}

/// The name of a field. Three numbers have no room for the unit, so it is here.
fn caption(language: Language, component: &str, field: &FieldSchema) -> String {
    let name = texts::field(language, component, field.name);
    let unit = texts::unit(component, field.name).trim();
    if field.kind == "vec3" && !unit.is_empty() {
        format!("{name} ({unit})")
    } else {
        name.to_owned()
    }
}

fn tip(language: Language, kind: ComponentKind, field: &FieldSchema) -> String {
    let mut lines = vec![texts::about_field(language, kind.name(), field)];
    if let (Some(min), Some(max)) = (field.min, field.max) {
        let max = widgets::shown(max) + texts::unit(kind.name(), field.name);
        lines.push(texts::limits(language, &widgets::shown(min), &max));
    }
    let technical = format!("{}.{}", kind.name(), field.name);
    lines.push(texts::technical(language, &technical));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use quilha_engine::scene::schemas;

    use super::*;

    /// A name that is cut would have to be guessed.
    #[test]
    fn the_names_of_the_fields_fit_in_their_column() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut long = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for language in Language::ALL {
                let mut names = Vec::new();
                for schema in schemas() {
                    for field in &schema.fields {
                        names.push(caption(language, schema.name, field));
                    }
                }
                let labels = [label::NAME, label::ID, label::PARENT, label::KIND];
                names.extend(labels.map(|label| label.get(language).to_owned()));
                for name in names {
                    let text = egui::WidgetText::from(name.as_str()).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Body,
                    );
                    if text.size().x > LABELS {
                        long.push((name, text.size().x));
                    }
                }
            }
        });
        // Nothing is painted.
        output.textures_delta.clear();
        assert!(long.is_empty(), "{long:?}");
    }
}
