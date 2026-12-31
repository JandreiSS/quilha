//! The components of the selection, at the right.
//!
//! Every control comes from [`schema`], so a component made later can be edited
//! without a change here. Only some fields get a list of what fits in them:
//! `Model.path`, `Sprite.image`, `Animation.clip` and those of `Surface`.

use egui::{
    Align, Color32, ComboBox, Layout, Popup, PopupCloseBehavior, Rect, Response, RichText,
    ScrollArea, Sense, Ui, pos2, vec2,
};
use quilha_engine::scene::{
    Command, ComponentData, ComponentKind, ComponentSchema, EntityRecord, FieldSchema, FieldValue,
    LightStatus, Model, Problem, SceneErrors, Sprite, Surface, Transform, schema,
};
use quilha_engine::{Asset, AssetKind, ProjectError};

use super::assets::Assets;
use super::icons::{self, Icon};
use super::material::MaterialPanel;
use super::widgets::{self, Change, Item, Number};
use super::{Pass, Tab, hierarchy, name_of, salted, theme, toolbar};
use crate::state::{Edit, Editor, Level, TextPlace, UsedMaterial, adding, material_name};
use crate::texts::{self, Language, Text, label, note};

/// Of the names of fields. The values take the rest.
const LABELS: f32 = 122.0;
/// Of the number next to a slider.
pub const NUMBER: f32 = 66.0;

#[derive(Default)]
pub struct Inspector {
    /// The list of components to add shows the files of this kind instead, for
    /// the component that needs one.
    choosing: Option<ComponentKind>,
    /// Shows only the components and the fields with this in their names.
    search: String,
    /// The same, in the list of components to add.
    search_new: String,
    /// The field of `search_new` had the focus once.
    searching: bool,
    /// Takes the place of all of it while a material is open.
    material: MaterialPanel,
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
        if pass.editor.material().is_some() {
            return self.material.show(ui, pass, assets);
        }
        let language = pass.language;
        ui.horizontal(|ui| {
            ui.set_min_height(theme::ROW);
            ui.add_space(theme::S1);
            ui.label(theme::title(label::INSPECTOR.get(language)));
        });
        let selected = pass.editor.selection();
        let record = selected.and_then(|id| pass.editor.document().entity(id));
        let Some(record) = record.cloned() else {
            return summary(ui, pass, assets);
        };
        let id = salted(&["inspector", "search"]);
        let hint = label::SEARCH_FIELD.get(language);
        let width = ui.available_width();
        let mark = "inspector/search";
        widgets::search(ui, pass, mark, id, &mut self.search, hint, width);
        ScrollArea::vertical()
            .id_salt(&record.id)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                theme::card().show(ui, |ui| head(ui, pass, &record));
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
                    let text = note::NOTHING_FOUND.get(language);
                    hierarchy::nothing(ui, Icon::Search, text, "");
                }
                self.add(ui, pass, assets, &record);
                ui.add_space(theme::S5);
            });
    }

    fn add(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, record: &EntityRecord) {
        let language = pass.language;
        let width = ui.available_width();
        let label = label::ADD_COMPONENT.get(language);
        let icon = Some(Icon::Plus);
        let response = widgets::wide_button(ui, icon, label, true, false, Some(width));
        pass.mark(ui, "inspector/add", &response);
        if response.clicked() {
            self.choosing = None;
            self.search_new.clear();
            self.searching = false;
        }
        Popup::from_toggle_button_response(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width((width - 14.0).max(300.0));
                if let Some(kind) = self.choosing {
                    let back = label::BACK.get(language);
                    let back = toolbar::button(ui, pass, "inspector/add/back", back, true, back);
                    if back {
                        self.choosing = None;
                    }
                    if kind == ComponentKind::Model {
                        ui.label(theme::title(label::CHOOSE_MODEL.get(language)));
                        let model = choose_model(ui, pass, assets, "inspector/add/model");
                        if let Some(path) = model {
                            let component = ComponentData::Model(Model { path });
                            set(pass, &record.id, component);
                            ui.close();
                        }
                    } else if kind == ComponentKind::Surface {
                        ui.label(theme::title(label::CHOOSE_MATERIAL.get(language)));
                        let mark = "inspector/add/material";
                        if let Some(path) = choose_material(ui, pass, assets, mark, None) {
                            let surface = Surface {
                                path,
                                ..Surface::default()
                            };
                            set(pass, &record.id, ComponentData::Surface(surface));
                            ui.close();
                        }
                    } else {
                        ui.label(theme::title(label::CHOOSE_IMAGE.get(language)));
                        let image = choose_image(ui, pass, assets, "inspector/add/image");
                        if let Some(image) = image {
                            add_sprite(pass, record, kind, image);
                            ui.close();
                        }
                    }
                    return;
                }
                self.search_component(ui, pass);
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let flat = pass.editor.is_flat();
                    let kinds = ComponentKind::ALL.iter().copied().filter(|&kind| {
                        record.component(kind).is_none()
                            && texts::finds_component(language, &self.search_new, kind.name())
                            // What is only of 3D scenes is not told in a 2D one.
                            // A model has no default to be refused with.
                            && !(flat
                                && (kind == ComponentKind::Model
                                    || is_of_3d(pass.editor, record, kind)))
                    });
                    // What can be chosen comes before what cannot.
                    let (can, cannot): (Vec<_>, Vec<_>) =
                        kinds.partition(|&kind| why_not(pass.editor, record, kind).is_none());
                    for &kind in &can {
                        self.offer(ui, pass, record, kind);
                    }
                    if !cannot.is_empty() {
                        ui.add_space(theme::S2);
                        ui.label(theme::small(label::NOT_FOR_THIS.get(language)));
                    }
                    for &kind in &cannot {
                        self.offer(ui, pass, record, kind);
                    }
                    if can.is_empty() && cannot.is_empty() {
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
        let hint = label::SEARCH_COMPONENT.get(pass.language);
        let width = ui.available_width();
        let mark = "inspector/add/search";
        widgets::search(ui, pass, mark, id, &mut self.search_new, hint, width);
    }

    fn offer(
        &mut self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        record: &EntityRecord,
        kind: ComponentKind,
    ) {
        let language = pass.language;
        let needs_file = needs_file(record, kind);
        let refused = why_not(pass.editor, record, kind);
        let schema = schema(kind);
        let name = texts::component(language, kind.name());
        let about = texts::about_component(language, &schema);
        let look = icons::of_component(kind);
        let mut response = ui.add_enabled(refused.is_none(), |ui: &mut Ui| {
            offer_line(ui, look, name, &about)
        });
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
            if needs_file {
                self.choosing = Some(kind);
            } else {
                match <[ComponentData; 1]>::try_from(bundle(pass.editor, record, kind)) {
                    Ok([alone]) => set(pass, &record.id, alone),
                    Err(components) => pass.edits.push(Edit::Add {
                        entity: record.id.clone(),
                        components,
                    }),
                }
                ui.close();
            }
        }
    }
}

/// Why an entity cannot have a component of this kind.
fn why_not(editor: &Editor, record: &EntityRecord, kind: ComponentKind) -> Option<SceneErrors> {
    // A model and an image have no default: there is a list to choose from. An
    // image is checked with one that only has the name of one.
    if kind == ComponentKind::Model {
        return None;
    }
    let mut components = bundle(editor, record, kind);
    for data in &mut components {
        if let ComponentData::Sprite(sprite) = data {
            "image.png".clone_into(&mut sprite.image);
        }
    }
    attempt(editor, &record.id, components).err()
}

fn attempt(
    editor: &Editor,
    entity: &str,
    mut parts: Vec<ComponentData>,
) -> Result<(), SceneErrors> {
    let Some(last) = parts.pop() else {
        return Ok(());
    };
    let mut document = editor.document().clone();
    document
        .apply_all(adding(entity, parts))
        .map_err(|error| error.errors)?;
    document.check_component(entity, &last)
}

/// Whether the list of files has to be asked for one before the component.
fn needs_file(record: &EntityRecord, kind: ComponentKind) -> bool {
    match kind {
        ComponentKind::Model | ComponentKind::Sprite | ComponentKind::Surface => true,
        ComponentKind::SpriteAnimation => record.component(ComponentKind::Sprite).is_none(),
        _ => false,
    }
}

/// Whether the entity, or one above it, has a character.
fn walks(editor: &Editor, record: &EntityRecord) -> bool {
    let above = |record: &&EntityRecord| {
        let parent = record.parent.as_deref()?;
        editor.document().entity(parent)
    };
    std::iter::successors(Some(record), above)
        .any(|record| record.component(ComponentKind::Walker).is_some())
}

/// What has to be added for the component to be there, in an order in which each
/// step is a valid scene. The component alone, if that is enough or if nothing
/// helps.
fn bundle(editor: &Editor, record: &EntityRecord, kind: ComponentKind) -> Vec<ComponentData> {
    use ComponentKind as Kind;
    let data = kind.default_data();
    let of_2d = matches!(
        kind,
        Kind::Sprite
            | Kind::SpriteAnimation
            | Kind::Body2d
            | Kind::BoxCollider2d
            | Kind::BallCollider2d
            | Kind::Hinge2d
            | Kind::Walker2d
            | Kind::Camera2d
    );
    let alone = vec![data.clone()];
    let of_player = matches!(kind, Kind::Locomotion | Kind::Gestures | Kind::PlayerView);
    if !of_2d && !of_player {
        return alone;
    }
    let lacks = |kind| record.component(kind).is_none();
    let mut parts = Vec::new();
    let moves = kind == Kind::Gestures && lacks(Kind::Locomotion);
    if (kind == Kind::Locomotion || moves) && !walks(editor, record) {
        parts.push(Kind::Walker.default_data());
    }
    if moves {
        parts.push(Kind::Locomotion.default_data());
    }
    if kind == Kind::PlayerView && lacks(Kind::Camera) {
        parts.push(Kind::Camera.default_data());
    }
    if lacks(Kind::Transform) {
        parts.push(ComponentData::Transform(Transform::default()));
    }
    if kind == Kind::SpriteAnimation && lacks(Kind::Sprite) {
        parts.push(Kind::Sprite.default_data());
    }
    if matches!(kind, Kind::Body2d | Kind::Hinge2d)
        && lacks(Kind::BoxCollider2d)
        && lacks(Kind::BallCollider2d)
    {
        let mut collider = Kind::BoxCollider2d.default_data();
        // As large as what is seen.
        if let (ComponentData::BoxCollider2d(solid), Some(ComponentData::Sprite(sprite))) =
            (&mut collider, record.component(Kind::Sprite))
        {
            (solid.width, solid.height) = (sprite.width, sprite.height);
        }
        parts.push(collider);
    }
    if kind == Kind::Hinge2d && lacks(Kind::Body2d) {
        let mut body = Kind::Body2d.default_data();
        // A hinge holds what moves. It already is dynamic, or cannot be told to.
        let _ = body.set_variant("Dynamic");
        parts.push(body);
    }
    parts.push(data);
    // Only what is needed: a collider below the entity may be enough.
    let simple = attempt(editor, &record.id, alone.clone()).is_ok();
    if simple || attempt(editor, &record.id, parts.clone()).is_err() && kind != Kind::Sprite {
        // With an image still to choose, it is judged with a name in its place.
        let named = |data: &ComponentData| matches!(data, ComponentData::Sprite(_));
        if simple || !parts.iter().any(named) {
            return alone;
        }
    }
    parts
}

/// Adds the sprite of a chosen image, and what was asked for with it.
fn add_sprite(pass: &mut Pass<'_>, record: &EntityRecord, kind: ComponentKind, image: String) {
    let mut components = bundle(pass.editor, record, kind);
    for data in &mut components {
        if let ComponentData::Sprite(sprite) = data {
            *sprite = pass.editor.shaped(Sprite {
                image: image.clone(),
                ..sprite.clone()
            });
        }
    }
    pass.edits.push(Edit::Add {
        entity: record.id.clone(),
        components,
    });
}

/// Whether it is refused only for the scene being 2D.
fn is_of_3d(editor: &Editor, record: &EntityRecord, kind: ComponentKind) -> bool {
    why_not(editor, record, kind).is_some_and(|errors| {
        let mut errors = errors.0.iter();
        errors.any(|error| matches!(error.problem, Problem::FlatScene { .. }))
    })
}

/// A component to add, with what it is for below its name.
fn offer_line(ui: &mut Ui, (icon, color): (Icon, Color32), name: &str, about: &str) -> Response {
    let width = ui.available_width();
    let about = ui.painter().layout(
        about.to_owned(),
        theme::font(theme::SMALL),
        theme::WEAK,
        width - 50.0,
    );
    let size = vec2(width, about.size().y + 32.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_enabled() && (response.hovered() || response.has_focus()) {
        ui.painter()
            .rect_filled(rect, theme::RADIUS, theme::HOVERED);
    }
    let painter = ui.painter();
    let at = rect.left_top() + vec2(20.0, 19.0);
    icons::paint(painter, icon, at, 20.0, color);
    let at = rect.left_top() + vec2(40.0, 6.0);
    let font = theme::strong(theme::BODY);
    painter.text(at, egui::Align2::LEFT_TOP, name, font, theme::BRIGHT);
    painter.galley(at + vec2(0.0, 19.0), about, theme::WEAK);
    response
}

/// How the scene is, while nothing is selected.
fn summary(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let entities = pass.editor.document().entities();
        let of = |kinds: &[ComponentKind]| {
            let has = |kind: &ComponentKind| {
                let mut kind = kinds.iter().filter(|&&other| other == *kind);
                kind.next().is_some()
            };
            let records = entities.iter();
            records
                .filter(|record| record.components.iter().any(|data| has(&data.kind())))
                .count()
        };
        use ComponentKind as Kind;
        let flat = pass.editor.is_flat();
        let counts = if flat {
            vec![
                (icons::SCENE, label::ENTITIES, entities.len()),
                (icons::IMAGE, label::SPRITES, of(&[Kind::Sprite])),
                (
                    icons::of_component(Kind::Body2d),
                    label::BODIES,
                    of(&[Kind::Body2d]),
                ),
            ]
        } else {
            vec![
                (icons::SCENE, label::ENTITIES, entities.len()),
                (
                    icons::of_component(Kind::Shape),
                    label::SHAPES,
                    of(&[Kind::Shape]),
                ),
                (icons::MODEL, label::MODELS, of(&[Kind::Model])),
                (
                    icons::of_component(Kind::PointLight),
                    label::LIGHTS,
                    of(&[Kind::PointLight, Kind::SpotLight, Kind::Sun]),
                ),
                (
                    icons::of_component(Kind::Body),
                    label::BODIES,
                    of(&[Kind::Body]),
                ),
            ]
        };
        // What there can only be one of, to go to it.
        let single: &[Kind] = if flat {
            &[Kind::Camera2d, Kind::Walker2d]
        } else {
            &[Kind::Camera, Kind::Sun, Kind::Sky, Kind::Fog, Kind::Walker]
        };
        let single = single.iter().map(|&kind| {
            let mut records = entities.iter();
            let found = records.find(|record| record.component(kind).is_some());
            (
                kind,
                found.map(|record| (record.id.clone(), record.name.clone())),
            )
        });
        let single: Vec<_> = single.collect();

        theme::card().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(theme::title(label::SCENE.get(language)));
            for ((icon, color), label, count) in counts {
                fact(ui, icon, color, label.get(language), &count.to_string());
            }
        });
        theme::card().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(theme::title(label::AMBIENCE.get(language)));
            for (kind, found) in single {
                let (icon, color) = icons::of_component(kind);
                let name = texts::component(language, kind.name());
                let Some((id, value)) = found else {
                    let none = match kind {
                        Kind::Fog | Kind::Walker | Kind::Walker2d => label::NOT_THERE,
                        _ => label::ABSENT,
                    };
                    fact(ui, icon, theme::FAINT, name, none.get(language));
                    continue;
                };
                let item = Item {
                    icon: Some((icon, color)),
                    keys: &value,
                    ..Item::new(icon, name)
                };
                let mark = format!("summary/{kind}");
                if item.show(ui, pass, &mark).clicked() {
                    pass.edits.push(Edit::Select(Some(id)));
                }
            }
        });
        if !flat {
            materials(ui, pass, assets);
        }
        theme::card().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = if flat {
                label::NOTICES
            } else {
                label::LIGHT_AND_NOTICES
            };
            ui.label(theme::title(title.get(language)));
            let (icon, color) = match pass.light {
                LightStatus::Outdated | LightStatus::Missing => (Icon::Warning, theme::WARNING),
                LightStatus::Current => (Icon::Good, theme::GOOD),
                _ => (Icon::Info, theme::WEAK),
            };
            // A 2D scene has no light.
            if !flat {
                let (text, _) = toolbar::light_text(pass);
                fact(ui, icon, color, text.get(language), "");
            }
            if matches!(pass.light, LightStatus::Outdated | LightStatus::Missing) {
                let label = toolbar::bake_label(pass);
                let free = !pass.editor.is_baking();
                let width = Some(ui.available_width());
                let bake = widgets::wide_button(ui, Some(Icon::Bake), label, free, false, width);
                ui.add_space(theme::S1);
                pass.mark(ui, "summary/bake", &bake);
                if bake.clicked() {
                    pass.edits.push(Edit::Bake);
                }
            }
            let (count, worst) = super::notices::worst(pass.editor);
            let (icon, color) = worst.map_or((Icon::Good, theme::GOOD), super::notices::sign);
            let text = texts::notices(language, count);
            let item = Item {
                icon: Some((icon, color)),
                ..Item::new(icon, &text)
            };
            if item.show(ui, pass, "summary/notices").clicked() {
                pass.shown.bottom = true;
                pass.shown.tab = Tab::Notices;
            }
        });
        ui.add_space(theme::S1);
        ui.vertical_centered(|ui| {
            ui.label(theme::small(note::PICK_SOMETHING.get(language)));
        });
    });
}

/// The materials of the scene, each with a way to put another in all of its places.
fn materials(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    let uses = pass.editor.materials_in_use();
    if uses.is_empty() {
        return;
    }
    theme::card().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
        ui.label(theme::title(label::MATERIALS.get(language)));
        for (at, used) in uses.iter().enumerate() {
            let mark = format!("summary/material/{at}");
            let (name, about, color) = match &used.material {
                UsedMaterial::File(path) => (
                    material_name(path).to_owned(),
                    path.clone(),
                    icons::MATERIAL.1,
                ),
                UsedMaterial::OfModel { model, part } => (part.clone(), model.clone(), theme::WEAK),
                UsedMaterial::Own(material) => {
                    let name = texts::component(language, ComponentKind::Material.name());
                    (
                        name.to_owned(),
                        String::new(),
                        widgets::preview(material.color),
                    )
                }
            };
            let users = texts::material_users(language, used.entities.len());
            let tip = [about, users].join("\n");
            ui.horizontal(|ui| {
                let size = vec2(ui.available_width() - 30.0, theme::ROW);
                let line = ui.allocate_ui(size, |ui| {
                    let count = used.entities.len().to_string();
                    let item = Item {
                        icon: Some((icons::MATERIAL.0, color)),
                        keys: &count,
                        ..Item::new(icons::MATERIAL.0, &name)
                    };
                    item.show(ui, pass, &mark).on_hover_text(tip.trim())
                });
                if line.inner.clicked() {
                    pass.edits.push(match &used.material {
                        UsedMaterial::File(path) => Edit::OpenMaterial(path.clone()),
                        _ => Edit::Select(used.entities.first().cloned()),
                    });
                }
                let tip = note::SWAP_HELP.get(language);
                let swap = widgets::icon_button(ui, Icon::Down, tip, true, false);
                let mark = format!("{mark}/swap");
                pass.mark(ui, &mark, &swap);
                Popup::menu(&swap).show(|ui| {
                    ui.set_width(340.0);
                    ui.label(theme::title(label::CHOOSE_MATERIAL.get(language)));
                    if let Some(to) = list_materials(ui, pass, assets, &mark) {
                        pass.edits.push(Edit::SwapMaterial {
                            from: used.material.clone(),
                            to,
                        });
                    }
                });
            });
        }
    });
}

/// Something that is so, in the same columns as the lines to click.
fn fact(ui: &mut Ui, icon: Icon, color: Color32, name: &str, value: &str) {
    let size = vec2(ui.available_width(), theme::ROW);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let middle = rect.center().y;
    icons::paint(
        ui.painter(),
        icon,
        pos2(rect.left() + 16.0, middle),
        16.0,
        color,
    );
    let at = pos2(rect.right() - 10.0, middle);
    let font = theme::font(theme::SMALL);
    let end = egui::Align2::RIGHT_CENTER;
    ui.painter().text(at, end, value, font, theme::WEAK);
    let place = Rect::from_min_max(pos2(rect.left() + 32.0, rect.top()), rect.max);
    widgets::line(ui, place, name, theme::font(theme::BODY), theme::TEXT);
}

/// Sign, name, id and parent.
fn head(ui: &mut Ui, pass: &mut Pass<'_>, record: &EntityRecord) {
    let language = pass.language;
    let id = &record.id;
    ui.horizontal(|ui| {
        let ((icon, color), _) = icons::of_entity(record);
        let (rect, _) = ui.allocate_exact_size(vec2(theme::ROW, theme::ROW), Sense::hover());
        icons::paint(ui.painter(), icon, rect.center(), 20.0, color);
        let width = ui.available_width();
        let field = salted(&["name", id]);
        let place = (id.as_str(), TextPlace::Name);
        let response = widgets::text(ui, pass, field, place, (&record.name, None), "", width);
        pass.mark(ui, "inspector/name", &response);
    });
    refused(ui, pass, "inspector/name", id, TextPlace::Name);
    row(
        ui,
        label::ID.get(language),
        "",
        note::ID_FIXED.get(language),
        |ui| {
            let text = theme::small(id);
            let label = egui::Label::new(text).truncate().selectable(true);
            let response = ui.add(label);
            pass.mark(ui, "inspector/id", &response);
        },
    );
    row(ui, label::PARENT.get(language), "", "", |ui| {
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
        .icon(chevron)
        .show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let none = Item::choice(label::NO_PARENT.get(language), parent.is_none());
            if none.show(ui, pass, &format!("{mark}/none")).clicked() {
                chosen = Some(None);
            }
            for (id, name) in choices {
                let same = name.to_lowercase() == id;
                let choice = Item {
                    keys: if same { "" } else { &id },
                    ..Item::choice(&name, parent == Some(id.as_str()))
                };
                if choice.show(ui, pass, &format!("{mark}/{id}")).clicked() {
                    chosen = Some(Some(id));
                }
            }
        });
    pass.mark(ui, mark, &combo.response);
    chosen.filter(|chosen| chosen.as_deref() != parent)
}

/// Of a list to choose from.
pub fn chevron(ui: &Ui, rect: Rect, visuals: &egui::style::WidgetVisuals, _open: bool) {
    let color = visuals.fg_stroke.color;
    icons::paint(ui.painter(), Icon::Down, rect.center(), 14.0, color);
}

/// A name at the left and its control at the right, in the same columns
/// everywhere.
pub fn row(ui: &mut Ui, label: &str, unit: &str, tip: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let size = vec2(LABELS, theme::ROW);
        let layout = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            let text = RichText::new(label).color(theme::WEAK);
            let name = ui.add(egui::Label::new(text).truncate());
            if !unit.is_empty() {
                ui.label(RichText::new(unit).size(theme::SMALL).color(theme::WEAK));
            }
            if !tip.is_empty() {
                name.on_hover_text(tip);
            }
        });
        control(ui);
    });
}

fn wrong(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, text: &str) {
    let text = RichText::new(text).size(theme::SMALL).color(theme::ERROR);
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
        theme::card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            self.title(ui, pass, &schema, &mut state);
            state.store(ui.ctx());
            for text in problems(language, pass.editor, self.entity, kind, None) {
                wrong(ui, pass, &self.mark, &text);
            }
            // What was searched for is always in sight.
            if !state.is_open() && self.search.is_none() {
                return;
            }
            if !schema.variants.is_empty() {
                self.variants(ui, pass, &schema);
            } else if schema.fields.is_empty() {
                ui.label(theme::small(texts::about_component(language, &schema)));
            }
            for field in &schema.fields {
                if self.search.is_some_and(|search| {
                    !texts::finds_field(language, search, kind.name(), field.name)
                }) {
                    continue;
                }
                let group = texts::group(kind.name(), field.name);
                if let Some(group) = group.filter(|_| self.search.is_none()) {
                    ui.add_space(theme::S1);
                    let text = theme::small(group.get(language)).font(theme::strong(11.0));
                    ui.label(text);
                }
                self.field(ui, pass, assets, field);
            }
        });
    }

    /// The name of the component, which opens and closes the card, and its menu.
    fn title(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        schema: &ComponentSchema,
        state: &mut egui::collapsing_header::CollapsingState,
    ) {
        let language = pass.language;
        let kind = self.data.kind();
        let name = texts::component(language, schema.name);
        ui.horizontal(|ui| {
            let size = vec2((ui.available_width() - 36.0).max(40.0), 24.0);
            let (rect, toggle) = ui.allocate_exact_size(size, Sense::click());
            let hot = toggle.hovered() || toggle.has_focus();
            let arrow = if state.is_open() {
                Icon::Down
            } else {
                Icon::Right
            };
            let color = if hot { theme::BRIGHT } else { theme::WEAK };
            let at = rect.left_center() + vec2(5.0, 0.0);
            icons::paint(ui.painter(), arrow, at, 16.0, color);
            let (icon, color) = icons::of_data(self.data);
            let at = rect.left_center() + vec2(25.0, 0.0);
            icons::paint(ui.painter(), icon, at, 18.0, color);
            let place = Rect::from_min_max(rect.left_top() + vec2(42.0, 0.0), rect.max);
            let font = theme::strong(theme::TITLE);
            widgets::line(ui, place, name, font, theme::BRIGHT);
            let toggle = toggle.on_hover_text(about(language, schema));
            pass.mark(ui, &self.mark, &toggle);
            if toggle.clicked() {
                state.toggle(ui);
            }
            let tip = label::MORE.get(language);
            let more = widgets::icon_button(ui, Icon::More, tip, true, false);
            pass.mark(ui, &format!("{}/menu", self.mark), &more);
            toolbar::popup(&more, 230.0, |ui| self.menu(ui, pass, kind, name));
        });
    }

    fn menu(&self, ui: &mut Ui, pass: &mut Pass<'_>, kind: ComponentKind, name: &str) {
        let language = pass.language;
        let default = kind.default_data();
        let document = pass.editor.document();
        // The one of a model has no path.
        let fits = default != *self.data && document.check_component(self.entity, &default).is_ok();
        let item = Item {
            enabled: fits,
            ..Item::new(Icon::Reset, label::RESET.get(language))
        };
        if item
            .show(ui, pass, &format!("{}/reset", self.mark))
            .clicked()
        {
            set(pass, self.entity, default);
        }
        ui.separator();
        let label = texts::remove_component(language, name);
        let item = Item::new(Icon::Delete, &label);
        let remove = item.show(ui, pass, &format!("{}/remove", self.mark));
        if remove.clicked() {
            pass.command(Command::RemoveComponent {
                entity: self.entity.to_owned(),
                component: kind,
            });
        }
    }

    fn variants(&self, ui: &mut Ui, pass: &mut Pass<'_>, schema: &ComponentSchema) {
        let language = pass.language;
        let now = self.data.variant().unwrap_or_default();
        row(
            ui,
            label::KIND.get(language),
            "",
            &about(language, schema),
            |ui| {
                let mark = format!("{}/variant", self.mark);
                let mut chosen = None;
                let combo = ComboBox::from_id_salt(&mark)
                    .selected_text(texts::variant(language, schema.name, now))
                    .width(ui.available_width())
                    .icon(chevron)
                    .show_ui(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for variant in &schema.variants {
                            let name = texts::variant(language, schema.name, variant.name);
                            let technical = format!("{}({})", schema.name, variant.name);
                            let choice = Item::choice(name, variant.name == now)
                                .show(ui, pass, &format!("{mark}/{}", variant.name))
                                .on_hover_text(format!(
                                    "{}\n{}",
                                    texts::about_variant(language, schema.name, variant),
                                    texts::technical(language, &technical)
                                ));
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
        let name = texts::field(language, kind.name(), field.name);
        // Three numbers have no room for it.
        let unit = match value {
            FieldValue::Vec3(_) => lone_unit(kind.name(), field),
            _ => "",
        };
        if let FieldValue::Map(parts) = &value {
            return self.parts(ui, pass, assets, &mark, parts);
        }
        let tip = tip(language, kind.name(), field);
        row(ui, name, unit, &tip, |ui| match value {
            FieldValue::Number(value) => {
                let mut width = ui.available_width();
                let mut changes = Vec::new();
                if let Some(range) = slides(kind.name(), field) {
                    let line = width - NUMBER - ui.spacing().item_spacing.x;
                    let id = salted(&[self.entity, &mark, "slider"]);
                    changes = widgets::slider(ui, pass, &mark, id, value, range, line);
                    width = NUMBER;
                }
                changes.extend(self.number(ui, pass, &mark, field, value, width, None, bad));
                for change in changes {
                    self.change(pass, field.name, change, FieldValue::Number);
                }
            }
            FieldValue::Bool(value) => {
                let mut value = value;
                let response = widgets::switch(ui, &mut value);
                pass.mark(ui, &mark, &response);
                if response.changed() {
                    self.put(pass, field.name, FieldValue::Bool(value));
                }
            }
            FieldValue::Vec3(value) => self.vec3(ui, pass, &mark, field, value, bad),
            FieldValue::Text(value) => self.text(ui, pass, assets, &mark, field, &value),
            FieldValue::Map(_) => {}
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
        letter: Option<(&'static str, Color32)>,
        wrong: bool,
    ) -> Vec<Change<f32>> {
        let number = Number {
            id: salted(&[self.entity, mark]),
            value,
            limits: [field.min, field.max],
            letter,
            unit: match letter {
                Some(_) if !lone_unit(self.data.kind().name(), field).is_empty() => "",
                _ => texts::unit(self.data.kind().name(), field.name),
            },
            wrong,
            whole: field.whole,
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
        ui.spacing_mut().item_spacing.x = theme::S1;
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
        let is_out = |value: f32| {
            field.min.is_some_and(|min| value < min) || field.max.is_some_and(|max| value > max)
        };
        let any_out = value.into_iter().any(is_out);
        let mut left = ui.available_width() - 2.0 * ui.spacing().item_spacing.x;
        for (axis, name) in names.into_iter().enumerate() {
            let width = (left / (3 - axis) as f32).floor();
            left -= width;
            let mark = format!("{mark}/{name}");
            const LETTERS: [[&str; 3]; 2] = [["X", "Y", "Z"], ["R", "G", "B"]];
            let letter = LETTERS[usize::from(field.color)][axis];
            let letter = Some((letter, theme::AXES[axis]));
            // The one that is out of its limits, if that is what is wrong.
            let bad = bad && (!any_out || is_out(value[axis]));
            for change in self.number(ui, pass, &mark, field, value[axis], width, letter, bad) {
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
        let is_image = kind == ComponentKind::Sprite && field.name == "image";
        let is_moves = kind == ComponentKind::Animation && field.name == "file";
        // A clip of the model or a file, in the same field.
        let is_move = matches!(kind, ComponentKind::Locomotion | ComponentKind::Gestures);
        let is_bone = kind == ComponentKind::Attach;
        let is_material = kind == ComponentKind::Surface && field.name == "path";
        let listed =
            is_model || is_clip || is_image || is_moves || is_material || is_move || is_bone;
        let list = match (listed, is_material) {
            (true, true) => 68.0,
            (true, false) => 34.0,
            _ => 0.0,
        };
        let hint = if is_clip {
            label::FIRST_CLIP.get(language)
        } else if is_moves {
            label::CLIPS_OF_MODEL.get(language)
        } else if is_move {
            label::NO_CLIP.get(language)
        } else if is_material {
            label::OF_THE_MODEL.get(language)
        } else {
            ""
        };
        let id = salted(&[self.entity, mark]);
        let width = ui.available_width() - list;
        let place = TextPlace::Field(kind, field.name);
        // The path of the file would hide the name of the clip.
        let short = value.rsplit_once('#').map(|(_, clip)| clip);
        let short = short.filter(|clip| is_move && !clip.is_empty());
        let place = (self.entity, place);
        let response = widgets::text(ui, pass, id, place, (value, short), hint, width);
        let response = if value.is_empty() {
            response
        } else {
            response.on_hover_text(value)
        };
        pass.mark(ui, mark, &response);
        let mut chosen = None;
        if listed {
            let icon = if is_clip || is_bone {
                Icon::Down
            } else {
                Icon::Folder
            };
            let tip = label::CHOOSE.get(language);
            let button = widgets::icon_button(ui, icon, tip, true, false);
            let list = format!("{mark}/list");
            pass.mark(ui, &list, &button);
            Popup::menu(&button).show(|ui| {
                let found = if is_model {
                    ui.set_width(380.0);
                    choose_model(ui, pass, assets, &list)
                } else if is_image {
                    ui.set_width(380.0);
                    choose_image(ui, pass, assets, &list)
                } else if is_moves {
                    ui.set_width(380.0);
                    let own = (
                        String::new(),
                        label::CLIPS_OF_MODEL.get(language).to_owned(),
                    );
                    choose_moves(ui, pass, assets, &list, value, vec![own])
                } else if is_move {
                    ui.set_width(380.0);
                    let mut own = vec![(String::new(), label::NO_CLIP.get(language).to_owned())];
                    let clips = pass.editor.preview().clip_names(self.entity).into_iter();
                    own.extend(clips.map(|clip| (clip.clone(), clip)));
                    choose_moves(ui, pass, assets, &list, value, own)
                } else if is_bone {
                    ui.set_width(220.0);
                    self.choose_bone(ui, pass, &list, value)
                } else if is_material {
                    ui.set_width(380.0);
                    let none = label::NO_MATERIAL.get(language);
                    choose_material(ui, pass, assets, &list, Some((value, none)))
                } else {
                    self.choose_clip(ui, pass, &list, value)
                };
                chosen = found;
            });
        }
        if is_material {
            edit_material(ui, pass, mark, value);
        }
        if chosen.is_some() && pass.editor.typed().is_some() {
            // It takes the place of what was typed.
            pass.edits.push(Edit::Cancel);
        }
        if let Some(text) = chosen.filter(|text| text != value) {
            match self.data {
                // As tall as the shape of the image asks.
                ComponentData::Sprite(sprite) if is_image => {
                    let sprite = pass.editor.shaped(Sprite {
                        image: text,
                        ..sprite.clone()
                    });
                    set(pass, self.entity, ComponentData::Sprite(sprite));
                }
                _ => self.put(pass, field.name, FieldValue::Text(text)),
            }
        }
    }

    /// A material for each part of the model.
    fn parts(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        assets: &Assets,
        mark: &str,
        parts: &std::collections::BTreeMap<String, String>,
    ) {
        let language = pass.language;
        let mut names = pass.editor.preview().part_names(self.entity);
        // Also the ones that the model does not have, to take them out.
        for name in parts.keys() {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        let caption = texts::field(language, "Surface", "parts");
        let caption = ui.label(theme::small(caption).font(theme::strong(11.0)));
        pass.mark(ui, mark, &caption);
        if names.is_empty() {
            ui.label(theme::small(note::PARTS_OF_MODELS.get(language)));
        }
        let whole = match self.data {
            ComponentData::Surface(surface) => surface.path.as_str(),
            _ => "",
        };
        for name in names {
            let mark = format!("{mark}/{name}");
            let own = parts.get(&name).map_or("", String::as_str);
            let none = if own.is_empty() && !whole.is_empty() && !parts.contains_key(&name) {
                material_name(whole)
            } else {
                label::OF_THE_MODEL.get(language)
            };
            row(ui, &name, "", &name, |ui| {
                let width = ui.available_width() - 34.0;
                let chosen = ui
                    .allocate_ui(theme::field(width), |ui| {
                        choose_file(
                            ui,
                            pass,
                            &assets.of(AssetKind::Material),
                            &mark,
                            (own, none),
                            note::NO_MATERIALS,
                            scene_material,
                        )
                    })
                    .inner;
                edit_material(ui, pass, &mark, own);
                if let Some(path) = chosen {
                    let mut parts = parts.clone();
                    if path.is_empty() {
                        parts.remove(&name);
                    } else {
                        parts.insert(name.clone(), path);
                    }
                    self.put(pass, "parts", FieldValue::Map(parts));
                }
            });
        }
        for text in problems(
            language,
            pass.editor,
            self.entity,
            ComponentKind::Surface,
            Some("parts"),
        ) {
            wrong(ui, pass, mark, &text);
        }
        let record = pass.editor.document().entity(self.entity);
        if record.is_some_and(|it| it.component(ComponentKind::Material).is_some()) {
            ui.label(theme::small(note::MATERIAL_UNUSED.get(language)));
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
            let item = Item::choice(label, clip == value);
            if item.show(ui, pass, &format!("{mark}/{clip}")).clicked() {
                chosen = Some(clip);
            }
        }
        chosen
    }

    /// The bones of the model that the entity is held to.
    fn choose_bone(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        mark: &str,
        value: &str,
    ) -> Option<String> {
        let record = pass.editor.document().entity(self.entity);
        let holder = record.and_then(|record| record.parent.clone());
        let bones = holder.map(|holder| pass.editor.preview().bone_names(&holder));
        let bones = bones.unwrap_or_default();
        if bones.is_empty() {
            ui.label(note::NO_BONES.get(pass.language));
        }
        let mut chosen = None;
        ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for bone in bones {
                let item = Item::choice(&bone, bone == value);
                if item.show(ui, pass, &format!("{mark}/{bone}")).clicked() {
                    chosen = Some(bone);
                }
            }
        });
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
            // Esc was for the control, which had not changed anything yet.
            Change::Drop => pass.acts.retain(|act| *act != super::Act::Escape),
        }
    }

    fn put(&self, pass: &mut Pass<'_>, field: &str, value: FieldValue) {
        let mut component = self.data.clone();
        if component.set_field(field, value).is_ok() {
            set(pass, self.entity, component);
        }
    }
}

/// Opens the material that a scene has at `path`.
fn edit_material(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, path: &str) {
    let file = Some(path).filter(|path| !path.is_empty());
    let file = file.and_then(|path| pass.editor.material_from_scene(path));
    let tip = label::OPEN_MATERIAL.get(pass.language);
    let edit = widgets::icon_button(ui, Icon::Rename, tip, file.is_some(), false);
    pass.mark(ui, &format!("{mark}/edit"), &edit);
    if let Some(file) = file.filter(|_| edit.clicked()) {
        pass.edits.push(Edit::OpenMaterial(file));
    }
}

/// The path that a material of the project has in the scene.
fn scene_material(pass: &Pass<'_>, material: &str) -> Result<String, ProjectError> {
    // Without a file there is no list to choose from.
    let scene = pass.editor.document().path().unwrap_or("x.ron".as_ref());
    pass.editor.project().material_path(scene, material)
}

/// The materials of the project. Returns the path that one has in the scene. With
/// the one that is there now and the name of having none, that is a choice too.
fn choose_material(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    assets: &Assets,
    mark: &str,
    now: Option<(&str, &str)>,
) -> Option<String> {
    if pass.editor.document().path().is_none() {
        ui.label(note::MATERIAL_NEEDS_FILE.get(pass.language));
        return None;
    }
    let files = assets.of(AssetKind::Material);
    list_files(
        ui,
        pass,
        &files,
        mark,
        now,
        note::NO_MATERIALS,
        scene_material,
    )
}

/// The materials of the project, by their own paths.
fn list_materials(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, mark: &str) -> Option<String> {
    if pass.editor.document().path().is_none() {
        ui.label(note::MATERIAL_NEEDS_FILE.get(pass.language));
        return None;
    }
    let files = assets.of(AssetKind::Material);
    let itself = |_: &Pass<'_>, path: &str| Ok(path.to_owned());
    list_files(ui, pass, &files, mark, None, note::NO_MATERIALS, itself)
}

/// Some files of the project, as a list that opens. `now` is the path that is there
/// and what to say when it is empty. Returns another one, which may be empty.
pub fn choose_file(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    files: &[&Asset],
    mark: &str,
    (now, none): (&str, &str),
    empty: Text,
    path_of: impl Fn(&Pass<'_>, &str) -> Result<String, ProjectError>,
) -> Option<String> {
    let mut chosen = None;
    let shown = now.rsplit('/').next().unwrap_or(now);
    let shown = match shown {
        "" => RichText::new(none).color(theme::WEAK),
        name => RichText::new(material_name(name)),
    };
    let combo = ComboBox::from_id_salt(mark)
        .selected_text(shown)
        .width(ui.available_width())
        .height(420.0)
        .truncate()
        .icon(chevron)
        .show_ui(ui, |ui| {
            ui.set_min_width(300.0);
            chosen = list_files(ui, pass, files, mark, Some((now, none)), empty, path_of);
        });
    let response = combo.response;
    let response = if now.is_empty() {
        response
    } else {
        response.on_hover_text(now)
    };
    pass.mark(ui, mark, &response);
    chosen.filter(|chosen| chosen != now)
}

fn list_files(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    files: &[&Asset],
    mark: &str,
    now: Option<(&str, &str)>,
    empty: Text,
    path_of: impl Fn(&Pass<'_>, &str) -> Result<String, ProjectError>,
) -> Option<String> {
    let language = pass.language;
    let mut chosen = None;
    if let Some((now, none)) = now {
        let item = Item::choice(none, now.is_empty());
        if item.show(ui, pass, &format!("{mark}/")).clicked() {
            chosen = Some(String::new());
        }
    }
    if files.is_empty() {
        ui.label(empty.get(language));
    }
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for file in files {
            let path = path_of(pass, &file.path);
            let is_now = |(now, _): (&str, &str)| path.as_ref().is_ok_and(|path| path == now);
            let item = Item {
                enabled: path.is_ok(),
                ..Item::choice(&file.path, now.is_some_and(is_now))
            };
            let mut response = item.show(ui, pass, &format!("{mark}/{}", file.path));
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(texts::project_error(language, error));
            }
            if response.clicked() {
                chosen = path.ok();
            }
        }
    });
    chosen
}

/// The images of the project. Returns the path that one has in the scene.
fn choose_image(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, mark: &str) -> Option<String> {
    let language = pass.language;
    let mut chosen = None;
    let Some(scene) = pass.editor.document().path().map(std::path::Path::to_owned) else {
        ui.label(note::IMAGE_NEEDS_FILE.get(language));
        return None;
    };
    let images = assets.of(AssetKind::Image);
    if images.is_empty() {
        ui.label(note::NO_IMAGES.get(language));
    }
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for image in images {
            let path = pass.editor.project().image_path(&scene, &image.path);
            let (icon, color) = icons::IMAGE;
            let item = Item {
                icon: Some((icon, color)),
                enabled: path.is_ok(),
                ..Item::new(icon, &image.path)
            };
            let mut response = item.show(ui, pass, &format!("{mark}/{}", image.path));
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(texts::project_error(language, error));
            }
            if response.clicked() {
                chosen = path.ok();
            }
        }
    });
    chosen
}

/// The clips of the project, after `own`: what else can be written, and how it is
/// shown. Returns the path that a file has in the scene.
fn choose_moves(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    assets: &Assets,
    mark: &str,
    value: &str,
    own: Vec<(String, String)>,
) -> Option<String> {
    let language = pass.language;
    let mut chosen = None;
    for (text, shown) in own {
        let item = Item::choice(&shown, text == value);
        if item.show(ui, pass, &format!("{mark}/{text}")).clicked() {
            chosen = Some(text);
        }
    }
    let Some(scene) = pass.editor.document().path().map(std::path::Path::to_owned) else {
        ui.label(note::CLIPS_NEED_FILE.get(language));
        return chosen;
    };
    let files = assets.of(AssetKind::Clips);
    if files.is_empty() {
        ui.label(note::NO_CLIPS.get(language));
    }
    ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for file in files {
            let path = pass.editor.project().clips_path(&scene, &file.path);
            let is_chosen = path.as_ref().is_ok_and(|path| path == value);
            let item = Item {
                enabled: path.is_ok(),
                ..Item::choice(&file.path, is_chosen)
            };
            let mut response = item.show(ui, pass, &format!("{mark}/{}", file.path));
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(texts::project_error(language, error));
            }
            if response.clicked() {
                chosen = path.ok();
            }
        }
    });
    chosen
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
        ui.spacing_mut().item_spacing.y = 1.0;
        for model in models {
            let path = pass.editor.project().model_path(&scene, &model.path);
            let (icon, color) = icons::MODEL;
            let item = Item {
                icon: Some((icon, color)),
                enabled: path.is_ok(),
                ..Item::new(icon, &model.path)
            };
            let mut response = item.show(ui, pass, &format!("{mark}/{}", model.path));
            if let Err(error) = &path {
                response = response.on_disabled_hover_text(texts::project_error(language, error));
            }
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

/// The limits of a number that is easier to find by sliding than by typing: the
/// ones that are close, and not by how many times.
/// The unit that is told once, next to the name. Degrees fit after each number.
fn lone_unit(owner: &str, field: &FieldSchema) -> &'static str {
    match texts::unit(owner, field.name) {
        "°" => "",
        unit => unit,
    }
}

pub fn slides(owner: &str, field: &FieldSchema) -> Option<[f32; 2]> {
    let (low, high) = (field.min?, field.max?);
    let angle = texts::unit(owner, field.name) == "°";
    let near = high - low <= 32.0 && (low <= 0.0 || high / low <= 100.0);
    (near || angle).then_some([low, high])
}

pub fn tip(language: Language, owner: &str, field: &FieldSchema) -> String {
    let mut lines = vec![texts::about_field(language, owner, field)];
    if let (Some(min), Some(max)) = (field.min, field.max) {
        let max = widgets::shown(max) + texts::unit(owner, field.name);
        lines.push(texts::limits(language, &widgets::shown(min), &max));
    }
    let technical = match owner {
        // They have no name in the file.
        "MaterialFile" | "Recipe" | "Images" => field.name.to_owned(),
        _ => format!("{owner}.{}", field.name),
    };
    lines.push(texts::technical(language, &technical));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use quilha_engine::scene::{Images, MaterialFile, Recipe};

    /// A name that is cut would have to be guessed.
    #[test]
    fn the_names_of_the_fields_fit_in_their_column() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut long = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for language in Language::ALL {
                let mut names = Vec::new();
                for &kind in ComponentKind::ALL {
                    for field in &schema(kind).fields {
                        let name = texts::field(language, kind.name(), field.name);
                        let vector = matches!(
                            kind.default_data().field(field.name),
                            Some(FieldValue::Vec3(_))
                        );
                        // As `row` writes it.
                        names.push(match lone_unit(kind.name(), field) {
                            unit if vector && !unit.is_empty() => format!("{name}  {unit}"),
                            _ => name.to_owned(),
                        });
                    }
                }
                for (owner, fields) in [
                    ("MaterialFile", MaterialFile::fields()),
                    ("Recipe", Recipe::fields()),
                    ("Images", Images::fields()),
                ] {
                    let fields = fields.iter();
                    names
                        .extend(fields.map(|it| texts::field(language, owner, it.name).to_owned()));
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
