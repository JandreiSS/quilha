//! The material that is open, in the place of the inspector: how it looks and the
//! numbers and images it is made of.
//!
//! As in the inspector, the controls come from the fields of the format.

use egui::{Color32, ComboBox, Rect, Ui, UiBuilder, pos2, vec2};
use quilha_engine::AssetKind;
use quilha_engine::scene::{
    FieldSchema, FieldValue, Images, MATERIAL_EXTENSION, MaterialFile, Recipe, RecipeKind, Texture,
};

use super::assets::Assets;
use super::icons::{self, Icon};
use super::inspector::{self, NUMBER, chevron, row};
use super::widgets::{self, Change, Item, Number};
use super::{Act, Pass, salted, theme};
use crate::state::{Edit, UsedMaterial, material_name};
use crate::texts::{self, label, note};
use crate::thumbnails::{Live, Solid};

/// The sides that a recipe can have, in pixels.
const PIXELS: [f32; 5] = [128.0, 256.0, 512.0, 1024.0, 2048.0];
/// The seeds end here.
const SEEDS: f32 = 1_000_000.0;

/// What the panel remembers.
#[derive(Default)]
pub struct MaterialPanel {
    /// What a material was asked to be shown on, by its path.
    solid: Option<(String, Solid)>,
}

/// The parts of a material that have fields of their own.
#[derive(Clone, Copy)]
enum Part {
    Surface,
    Recipe,
    Images,
}

impl Part {
    /// As the texts know it.
    fn name(self) -> &'static str {
        match self {
            Self::Surface => "MaterialFile",
            Self::Recipe => "Recipe",
            Self::Images => "Images",
        }
    }

    fn fields(self) -> Vec<FieldSchema> {
        match self {
            Self::Surface => MaterialFile::fields(),
            Self::Recipe => Recipe::fields(),
            Self::Images => Images::fields(),
        }
    }

    fn read(self, material: &MaterialFile, field: &str) -> Option<FieldValue> {
        match (self, &material.texture) {
            (Self::Surface, _) => material.field(field),
            (Self::Recipe, Texture::Recipe(recipe)) => recipe.field(field),
            (Self::Images, Texture::Images(images)) => images.field(field),
            _ => None,
        }
    }

    /// The material with another value, which is brought within what it can be.
    fn write(
        self,
        material: &MaterialFile,
        field: &FieldSchema,
        value: FieldValue,
    ) -> MaterialFile {
        let fit = |number: f32| {
            let number = if field.whole { number.round() } else { number };
            let number = number.max(field.min.unwrap_or(f32::MIN));
            let number = number.min(field.max.unwrap_or(f32::MAX));
            // Between none and the least there is nothing.
            if field.name == "size" && number > 0.0 {
                number.max(0.01)
            } else {
                number
            }
        };
        let value = match value {
            FieldValue::Number(number) => FieldValue::Number(fit(number)),
            FieldValue::Vec3(numbers) => FieldValue::Vec3(numbers.map(fit)),
            other => other,
        };
        let mut material = material.clone();
        match (self, &mut material.texture) {
            (Self::Surface, _) => material.set_field(field.name, value),
            (Self::Recipe, Texture::Recipe(recipe)) => recipe.set_field(field.name, value),
            (Self::Images, Texture::Images(images)) => images.set_field(field.name, value),
            _ => false,
        };
        material
    }
}

/// Another texture in a material. A recipe brings how it is laid, which a leaf and
/// a wall do not have in common; the color of what was plain would only darken it.
pub fn with_texture(material: &MaterialFile, texture: Texture) -> MaterialFile {
    let start = match &texture {
        Texture::Recipe(recipe) => MaterialFile::from_recipe(recipe.kind),
        _ => MaterialFile::default(),
    };
    let was_made = !matches!(material.texture, Texture::Images(_));
    let laid = matches!(texture, Texture::Recipe(_)) || was_made;
    MaterialFile {
        size: if laid { start.size } else { material.size },
        cutoff: if laid { start.cutoff } else { material.cutoff },
        double_sided: if laid {
            start.double_sided
        } else {
            material.double_sided
        },
        color: match (&material.texture, &texture) {
            (Texture::None, Texture::None) => material.color,
            (Texture::None, _) => start.color,
            _ => material.color,
        },
        texture,
        ..material.clone()
    }
}

/// Each kind of texture there is, with a name for its control.
pub fn textures() -> Vec<(&'static str, Texture)> {
    let recipes = RecipeKind::ALL.map(|kind| (kind.name(), Texture::Recipe(Recipe::new(kind))));
    let others = [
        ("Images", Texture::Images(Images::default())),
        ("None", Texture::None),
    ];
    recipes.into_iter().chain(others).collect()
}

fn is_same_kind(a: &Texture, b: &Texture) -> bool {
    match (a, b) {
        (Texture::Recipe(a), Texture::Recipe(b)) => a.kind == b.kind,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// A seed that was not seen yet, always the same after the same one.
fn next_seed(seed: f32) -> f32 {
    // Coprime with the number of seeds, so that all of them come up.
    ((f64::from(seed) + 381_679.0) % f64::from(SEEDS)) as f32
}

impl MaterialPanel {
    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let Some(open) = pass.editor.material().cloned() else {
            return;
        };
        let material = open.shown().clone();
        ui.horizontal(|ui| self.bar(ui, pass, &open.path));
        egui::ScrollArea::vertical()
            .id_salt(("material", &open.path))
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let solid = self.solid(&open.path, &material);
                let live = Live {
                    file: open.file().to_owned(),
                    material: material.clone(),
                    images: open.images().clone(),
                    draft: open.is_draft(),
                    solid,
                };
                theme::card().show(ui, |ui| self.look(ui, pass, &open.path, live));
                let sheet = Sheet {
                    path: &open.path,
                    file: open.file(),
                    material: &material,
                };
                theme::card().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 5.0;
                    sheet.texture(ui, pass, assets);
                });
                theme::card().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(theme::title(label::SURFACE.get(pass.language)));
                    sheet.fields(ui, pass, assets, Part::Surface);
                });
                ui.label(theme::small(note::SAVED_AT_ONCE.get(pass.language)));
                ui.add_space(theme::S5);
            });
    }

    fn solid(&self, path: &str, material: &MaterialFile) -> Solid {
        let chosen = self.solid.as_ref().filter(|(known, _)| known == path);
        chosen.map_or_else(|| Solid::of(material), |(_, solid)| *solid)
    }

    /// The way back, the name and what can be done with the whole of it.
    fn bar(&self, ui: &mut Ui, pass: &mut Pass<'_>, path: &str) {
        let language = pass.language;
        ui.set_min_height(theme::ROW);
        ui.spacing_mut().item_spacing.x = 2.0;
        let back = label::BACK.get(language);
        let back = widgets::icon_button(ui, Icon::Close, back, true, false);
        pass.mark(ui, "material/back", &back);
        if back.clicked() {
            pass.edits.push(Edit::CloseMaterial);
        }
        let width = (ui.available_width() - 3.0 * 30.0).max(60.0);
        let (rect, name) = ui.allocate_exact_size(theme::field(width), egui::Sense::hover());
        let (icon, color) = icons::MATERIAL;
        let at = rect.left_center() + vec2(12.0, 0.0);
        icons::paint(ui.painter(), icon, at, 18.0, color);
        let place = Rect::from_min_max(rect.min + vec2(26.0, 0.0), rect.max);
        let font = theme::strong(theme::TITLE);
        widgets::line(ui, place, material_name(path), font, theme::BRIGHT);
        pass.mark(ui, "material/name", &name.on_hover_text(path));
        for (mark, icon, act) in [
            ("material/undo", Icon::Undo, Act::Undo),
            ("material/redo", Icon::Redo, Act::Redo),
        ] {
            let on = act.applies(pass);
            let button = widgets::icon_button(ui, icon, &act.tip(language), on, false);
            pass.mark(ui, mark, &button);
            if button.clicked() {
                pass.acts.push(act);
            }
        }
        let tip = label::DUPLICATE.get(language);
        let copy = widgets::icon_button(ui, Icon::Duplicate, tip, true, false);
        pass.mark(ui, "material/duplicate", &copy);
        if copy.clicked() {
            pass.edits.push(Edit::DuplicateMaterial);
        }
    }

    /// The picture, what it is on, who uses the material and a way to use it.
    fn look(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, path: &str, live: Live) {
        let language = pass.language;
        let now = live.solid;
        let width = ui.available_width();
        let size = vec2(width, (width * 0.55).round().min(240.0));
        let (rect, picture) = ui.allocate_exact_size(size, egui::Sense::hover());
        pass.mark(ui, "material/picture", &picture);
        let round = theme::RADIUS;
        match pass.thumbnails.material(live) {
            Some(texture) => {
                let whole = crate::thumbnails::SIZE;
                let wanted = rect.aspect_ratio() / (whole.0 as f32 / whole.1 as f32);
                let part = vec2(wanted.min(1.0), wanted.recip().min(1.0));
                let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
                let shape = egui::epaint::RectShape::filled(rect, round, Color32::WHITE);
                ui.painter().add(shape.with_texture(texture, uv));
            }
            None => {
                ui.painter().rect_filled(rect, round, theme::DEEP);
                let (icon, color) = icons::MATERIAL;
                let color = color.gamma_multiply(0.8);
                icons::paint(ui.painter(), icon, rect.center(), 40.0, color);
            }
        }
        // Over a corner of the picture.
        let corner = Rect::from_min_max(rect.min + vec2(6.0, rect.height() - 34.0), rect.max);
        let mut over = ui.new_child(UiBuilder::new().max_rect(corner));
        let solids = [
            ("material/on/sphere", label::SPHERE, Solid::Sphere),
            ("material/on/cube", label::CUBE, Solid::Cube),
            ("material/on/plane", label::PLANE, Solid::Plane),
        ];
        let solids = solids.map(|(mark, name, solid)| (mark, name.get(language), solid));
        if let Some(solid) = widgets::choices(&mut over, pass, &solids, now) {
            self.solid = Some((path.to_owned(), solid));
        }
        let this = UsedMaterial::File(path.to_owned());
        let uses = pass.editor.materials_in_use();
        let users = uses.iter().find(|used| used.material == this);
        let users = users.map_or(0, |used| used.entities.len());
        let users = ui.label(theme::small(texts::material_users(language, users)));
        pass.mark(ui, "material/users", &users);

        let selected = pass.editor.selection().map(str::to_owned);
        let covered = selected.filter(|id| pass.editor.can_cover(id));
        let label = label::TO_SELECTION.get(language);
        let on = covered.is_some();
        let apply = widgets::wide_button(ui, Some(Icon::Check), label, on, false, Some(width));
        let apply = apply.on_disabled_hover_text(note::SELECT_TO_APPLY.get(language));
        pass.mark(ui, "material/apply", &apply);
        if let Some(entity) = covered.filter(|_| apply.clicked()) {
            pass.edits.push(Edit::ApplyMaterial {
                entity,
                part: None,
                material: path.to_owned(),
            });
        }
    }
}

/// The material whose controls are being shown.
struct Sheet<'a> {
    path: &'a str,
    file: &'a std::path::Path,
    material: &'a MaterialFile,
}

impl Sheet<'_> {
    fn texture(&self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let language = pass.language;
        let now = &self.material.texture;
        ui.label(theme::title(label::TEXTURE.get(language)));
        row(ui, label::KIND.get(language), "", "", |ui| {
            let mark = "material/texture";
            let mut chosen = None;
            let combo = ComboBox::from_id_salt(mark)
                .selected_text(texts::texture(now).get(language))
                .width(ui.available_width())
                .height(320.0)
                .icon(chevron)
                .show_ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for (name, texture) in textures() {
                        let label = texts::texture(&texture).get(language);
                        let choice = Item::choice(label, is_same_kind(&texture, now));
                        if choice.show(ui, pass, &format!("{mark}/{name}")).clicked() {
                            chosen = Some(texture);
                        }
                    }
                });
            pass.mark(ui, mark, &combo.response);
            if let Some(texture) = chosen.filter(|texture| !is_same_kind(texture, now)) {
                let material = with_texture(self.material, texture);
                pass.edits.push(Edit::SetMaterial(material));
            }
        });
        match now {
            Texture::None => {}
            Texture::Images(_) => {
                self.fields(ui, pass, assets, Part::Images);
                ui.label(theme::small(note::NORMAL_HELP.get(language)));
            }
            Texture::Recipe(recipe) => {
                self.fields(ui, pass, assets, Part::Recipe);
                let label = label::ANOTHER_SEED.get(language);
                let width = Some(ui.available_width());
                let icon = Some(Icon::Reset);
                let another = widgets::wide_button(ui, icon, label, true, false, width);
                pass.mark(ui, "material/another-seed", &another);
                if another.clicked() {
                    let texture = Texture::Recipe(Recipe {
                        seed: next_seed(recipe.seed),
                        ..recipe.clone()
                    });
                    pass.edits.push(Edit::SetMaterial(MaterialFile {
                        texture,
                        ..self.material.clone()
                    }));
                }
            }
        }
    }

    fn fields(&self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets, part: Part) {
        for field in part.fields() {
            let Some(value) = part.read(self.material, field.name) else {
                continue;
            };
            self.field(ui, pass, assets, part, &field, value);
        }
    }

    fn field(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        assets: &Assets,
        part: Part,
        field: &FieldSchema,
        value: FieldValue,
    ) {
        let language = pass.language;
        let owner = part.name();
        let mark = format!("material/{owner}/{}", field.name);
        let name = match (&self.material.texture, field.name) {
            // It is something else in each kind.
            (Texture::Recipe(recipe), "accent") => texts::accent(recipe.kind).get(language),
            _ => texts::field(language, owner, field.name),
        };
        let tip = inspector::tip(language, owner, field);
        row(ui, name, "", &tip, |ui| match value {
            FieldValue::Number(value) if field.name == "pixels" => {
                self.pixels(ui, pass, &mark, field, value);
            }
            FieldValue::Number(value) => {
                let mut width = ui.available_width();
                let mut changes = Vec::new();
                if let Some(range) = inspector::slides(owner, field) {
                    let line = width - NUMBER - ui.spacing().item_spacing.x;
                    let id = salted(&[self.path, &mark, "slider"]);
                    changes = widgets::slider(ui, pass, &mark, id, value, range, line);
                    width = NUMBER;
                }
                let number = Number {
                    id: salted(&[self.path, &mark]),
                    value,
                    limits: [field.min, field.max],
                    letter: None,
                    unit: texts::unit(owner, field.name),
                    wrong: false,
                    whole: field.whole,
                };
                let (response, more) = number.show(ui, width);
                pass.mark(ui, &mark, &response);
                changes.extend(more);
                for change in changes {
                    self.change(pass, part, field, change, FieldValue::Number);
                }
            }
            FieldValue::Bool(mut value) => {
                let response = widgets::switch(ui, &mut value);
                pass.mark(ui, &mark, &response);
                if response.changed() {
                    self.put(pass, part, field, FieldValue::Bool(value));
                }
            }
            FieldValue::Vec3(value) => {
                ui.spacing_mut().item_spacing.x = theme::S1;
                let limits = [field.min, field.max];
                let id = salted(&[self.path, &mark]);
                for change in widgets::color(ui, pass, &mark, id, value, limits) {
                    self.change(pass, part, field, change, FieldValue::Vec3);
                }
                let mut left = ui.available_width() - 2.0 * ui.spacing().item_spacing.x;
                for (at, (name, letter)) in [("r", "R"), ("g", "G"), ("b", "B")].iter().enumerate()
                {
                    let width = (left / (3 - at) as f32).floor();
                    left -= width;
                    let mark = format!("{mark}/{name}");
                    let number = Number {
                        id: salted(&[self.path, &mark]),
                        value: value[at],
                        limits,
                        letter: Some((letter, theme::AXES[at])),
                        unit: "",
                        wrong: false,
                        whole: false,
                    };
                    let (response, changes) = number.show(ui, width);
                    pass.mark(ui, &mark, &response);
                    for change in changes {
                        self.change(pass, part, field, change, |number| {
                            let mut value = value;
                            value[at] = number;
                            FieldValue::Vec3(value)
                        });
                    }
                }
            }
            FieldValue::Text(value) => {
                let none = label::NO_IMAGE.get(language);
                let chosen = inspector::choose_file(
                    ui,
                    pass,
                    &assets.of(AssetKind::Image),
                    &mark,
                    (&value, none),
                    note::NO_IMAGES,
                    |pass, image| pass.editor.project().texture_path(self.file, image),
                );
                if let Some(image) = chosen {
                    self.put(pass, part, field, FieldValue::Text(image));
                }
            }
            FieldValue::Map(_) => {}
        });
    }

    fn pixels(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        mark: &str,
        field: &FieldSchema,
        value: f32,
    ) {
        let mut chosen = None;
        let combo = ComboBox::from_id_salt(mark)
            .selected_text(value.to_string())
            .width(ui.available_width())
            .icon(chevron)
            .show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for pixels in PIXELS {
                    let text = pixels.to_string();
                    let choice = Item::choice(&text, pixels == value);
                    if choice.show(ui, pass, &format!("{mark}/{text}")).clicked() {
                        chosen = Some(pixels);
                    }
                }
            });
        pass.mark(ui, mark, &combo.response);
        if let Some(pixels) = chosen.filter(|&pixels| pixels != value) {
            self.put(pass, Part::Recipe, field, FieldValue::Number(pixels));
        }
    }

    /// Shows a value that is not decided yet, or settles the one that is shown.
    fn change<T>(
        &self,
        pass: &mut Pass<'_>,
        part: Part,
        field: &FieldSchema,
        change: Change<T>,
        value: impl FnOnce(T) -> FieldValue,
    ) {
        match change {
            Change::Show(shown) => {
                let material = part.write(self.material, field, value(shown));
                pass.edits.push(Edit::DraftMaterial(material));
            }
            Change::Keep => pass.edits.push(Edit::Commit),
            Change::Drop if pass.editor.material().is_some_and(|it| it.is_draft()) => {
                pass.edits.push(Edit::Cancel);
            }
            // Esc was for the control, which had not changed anything yet.
            Change::Drop => pass.acts.retain(|act| *act != Act::Escape),
        }
    }

    fn put(&self, pass: &mut Pass<'_>, part: Part, field: &FieldSchema, value: FieldValue) {
        let material = part.write(self.material, field, value);
        pass.edits.push(Edit::SetMaterial(material));
    }
}

/// Whether a file of the list is a material.
pub fn is_material(path: &str) -> bool {
    path.ends_with(MATERIAL_EXTENSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leaf_becomes_a_wall_and_a_wall_takes_images() {
        let leaf = MaterialFile::from_recipe(RecipeKind::Leaf);
        let stone = with_texture(&leaf, Texture::Recipe(Recipe::new(RecipeKind::Stone)));
        assert_eq!(stone, MaterialFile::from_recipe(RecipeKind::Stone));

        let plain = MaterialFile {
            color: [0.5, 0.0, 0.0],
            roughness: 0.2,
            ..MaterialFile::default()
        };
        let images = with_texture(&plain, Texture::Images(Images::default()));
        assert_eq!((images.color, images.roughness), ([1.0; 3], 0.2));
    }

    #[test]
    fn what_is_written_is_always_valid() {
        let material = MaterialFile::from_recipe(RecipeKind::Bark);
        for part in [Part::Surface, Part::Recipe] {
            for field in part.fields() {
                for number in [-5.0, 0.004, 0.3, 7.7, 1e7] {
                    let value = match field.default {
                        FieldValue::Number(_) if field.name != "pixels" => {
                            FieldValue::Number(number)
                        }
                        FieldValue::Vec3(_) => FieldValue::Vec3([number; 3]),
                        _ => continue,
                    };
                    let written = part.write(&material, &field, value);
                    assert!(written.validate().is_ok(), "{} {number}", field.name);
                }
            }
        }
    }

    #[test]
    fn another_seed_is_another_and_stays_within_the_limits() {
        let mut seed = 0.0;
        for _ in 0..1000 {
            let next = next_seed(seed);
            assert!(next != seed && (0.0..SEEDS).contains(&next) && next.fract() == 0.0);
            seed = next;
        }
    }
}
