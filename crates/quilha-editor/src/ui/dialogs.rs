//! What has to be answered before going on: names, files and questions.

use egui::{
    Align, Id, Key, Layout, Modal, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use quilha_engine::AssetKind;
use quilha_engine::glam::Vec3;
use quilha_engine::scene::{Command, ComponentData, MaterialFile, Recipe, RecipeKind, Texture};

use super::assets::Assets;
use super::icons::{self, Icon};
use super::{Act, Pass, SHORTCUTS, hierarchy, inspector, material, salted, theme, widgets};
use crate::state::{
    Answer, Edit, Editor, Question, Template, Updating, with_extension, with_material_extension,
};
use crate::texts::{self, Language, Text, fold, label, note};

pub enum Dialog {
    New(PathField),
    NewFlat(PathField),
    Open(PathField),
    SaveAs(PathField),
    NewMaterial(NewMaterial),
    Create(Create),
    Shortcuts,
}

#[derive(Default)]
pub struct PathField {
    path: String,
    started: bool,
}

pub struct Create {
    template: Template,
    name: String,
    /// The name is not the one of the template anymore.
    named: bool,
    parent: Option<String>,
    started: bool,
}

pub struct NewMaterial {
    texture: Texture,
    path: String,
    /// The path is not the one of the kind of texture anymore.
    named: bool,
    started: bool,
}

impl Dialog {
    pub fn new_material() -> Self {
        Self::NewMaterial(NewMaterial {
            texture: Texture::Recipe(Recipe::new(RecipeKind::ALL[0])),
            path: String::new(),
            named: false,
            started: false,
        })
    }

    /// Suggests the folder of the scene that is open.
    pub fn new_scene(editor: &Editor) -> Self {
        Self::New(beside(editor))
    }

    pub fn new_flat_scene(editor: &Editor) -> Self {
        Self::NewFlat(beside(editor))
    }

    pub fn open() -> Self {
        Self::Open(PathField::default())
    }

    pub fn save_as(editor: &Editor) -> Self {
        Self::SaveAs(PathField {
            path: place(editor),
            started: false,
        })
    }

    pub fn create(parent: Option<String>) -> Self {
        let template = Template::Empty;
        Self::Create(Create {
            template,
            name: String::new(),
            named: false,
            parent,
            started: false,
        })
    }
}

/// A path field with the folder of the scene that is open.
fn beside(editor: &Editor) -> PathField {
    let mut path = place(editor);
    path.truncate(path.rfind('/').map_or(0, |at| at + 1));
    PathField {
        path,
        started: false,
    }
}

/// The path of the scene from the folder of the project, with `/`.
fn place(editor: &Editor) -> String {
    let Some(path) = editor.document().path() else {
        return String::new();
    };
    // Where the project is, as the paths that come from it have it.
    let root = editor.project().writable("x.ron", "ron").ok();
    let root = root.as_deref().and_then(std::path::Path::parent);
    let inside = root.and_then(|root| path.strip_prefix(root).ok());
    inside.unwrap_or(path).to_string_lossy().replace('\\', "/")
}

pub fn show(
    ctx: &egui::Context,
    pass: &mut Pass<'_>,
    dialog: &mut Option<Dialog>,
    assets: &Assets,
) {
    if let Some(question) = pass.editor.question().cloned() {
        return ask(ctx, pass, dialog, &question);
    }
    let Some(open) = dialog else {
        if let Some(updating) = pass.editor.updating().cloned() {
            update(ctx, pass, &updating);
        }
        return;
    };
    let width = match open {
        Dialog::Create(_) => 480.0,
        Dialog::Open(_) => 620.0,
        Dialog::Shortcuts => 740.0,
        _ => 480.0,
    };
    // Of a list, with room for what is around it.
    let list = (ctx.content_rect().height() - 260.0).clamp(80.0, 360.0);
    let shown = modal(ctx, "dialog").show(ctx, |ui| {
        ui.set_width(width);
        match open {
            Dialog::New(field) => {
                let path = path_dialog(ui, pass, field, label::NEW_SCENE, true);
                path.map(|answer| {
                    answer.map(|path| Edit::New {
                        path,
                        discard: false,
                    })
                })
            }
            Dialog::NewFlat(field) => {
                let path = path_dialog(ui, pass, field, label::NEW_FLAT, true);
                path.map(|answer| {
                    answer.map(|path| Edit::NewFlat {
                        path,
                        discard: false,
                    })
                })
            }
            Dialog::SaveAs(field) => {
                let path = path_dialog(ui, pass, field, label::SAVE_AS, false);
                path.map(|answer| {
                    answer.map(|path| Edit::SaveAs {
                        path,
                        overwrite: false,
                    })
                })
            }
            Dialog::Open(field) => open_dialog(ui, pass, field, assets, list),
            Dialog::Create(create) => create.show(ui, pass),
            Dialog::NewMaterial(new) => new.show(ui, pass),
            Dialog::Shortcuts => shortcuts(ui, pass),
        }
    });
    let away = shown.should_close();
    if let Some(answer) = shown.inner {
        pass.edits.extend(answer);
        *dialog = None;
    } else if away {
        *dialog = None;
    }
}

fn modal(ctx: &egui::Context, name: &str) -> Modal {
    Modal::new(Id::unique(name)).frame(theme::dialog(ctx))
}

/// `Some(None)` closes the dialog and does nothing.
type Closing = Option<Option<Edit>>;

/// Buttons at the right end, the one that goes on last. Returns what was chosen.
fn buttons(ui: &mut Ui, pass: &mut Pass<'_>, go_on: &str, enabled: bool) -> Option<bool> {
    let language = pass.language;
    let mut answer = None;
    ui.add_space(theme::S3);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), theme::ROW),
        Layout::right_to_left(Align::Center),
        |ui| {
            let ok = widgets::wide_button(ui, None, go_on, enabled, true, Some(96.0));
            pass.mark(ui, "dialog/ok", &ok);
            let entered = enabled && ui.input(|input| input.key_pressed(Key::Enter));
            if ok.clicked() || entered {
                answer = Some(true);
            }
            let cancel = label::CANCEL.get(language);
            let cancel = widgets::wide_button(ui, None, cancel, true, false, None);
            pass.mark(ui, "dialog/cancel", &cancel);
            if cancel.clicked() {
                answer = Some(false);
            }
        },
    );
    answer
}

/// A field with a caption, focused when the dialog opens.
fn caption_field(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    caption: &str,
    text: &mut String,
    started: &mut bool,
    select: bool,
) -> bool {
    ui.label(theme::small(caption));
    let id = salted(&["dialog", mark]);
    if !*started {
        // The focus is lost again in the frame that only measures the dialog, and in
        // the one of the click that opened it.
        *started = ui.is_enabled() && !ui.input(|input| input.pointer.any_click());
        ui.memory_mut(|memory| memory.request_focus(id));
        if select {
            widgets::select_all(ui, id, text);
        }
    }
    let field = widgets::field(text, id).desired_width(ui.available_width());
    let response = ui.add(field.cursor_at_end(true));
    widgets::focus_ring(ui, response.rect, &response);
    pass.mark(ui, mark, &response);
    response.changed()
}

/// Why there cannot be a scene at `path`.
fn refused(language: Language, editor: &Editor, path: &str, is_new: bool) -> Option<String> {
    let path = with_extension(path.to_owned());
    match editor.project().writable(&path, "ron") {
        Err(error) => Some(texts::project_error(language, &error)),
        Ok(file) => (is_new && file.exists()).then(|| texts::already_there(language, &path)),
    }
}

fn path_dialog(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    field: &mut PathField,
    title: Text,
    is_new: bool,
) -> Option<Option<String>> {
    let language = pass.language;
    let go_on = if is_new { label::CREATE } else { label::SAVE };
    let go_on = go_on.get(language);
    ui.label(theme::heading(title.get(language)));
    ui.add_space(4.0);
    let PathField { path, started } = field;
    caption_field(
        ui,
        pass,
        "dialog/path",
        label::PATH.get(language),
        path,
        started,
        false,
    );
    ui.label(theme::small(note::PATH_HELP.get(language)));
    let name = path.trim();
    let whole = !name.is_empty() && !name.ends_with('/');
    // Told now, while it can still be corrected here.
    let refused = if whole {
        refused(language, pass.editor, name, is_new)
    } else {
        None
    };
    if let Some(text) = &refused {
        let label = ui.label(RichText::new(text).size(theme::SMALL).color(theme::ERROR));
        pass.mark(ui, "dialog/error", &label);
    }
    let answer = buttons(ui, pass, go_on, whole && refused.is_none())?;
    Some(answer.then(|| name.to_owned()))
}

fn open_dialog(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    field: &mut PathField,
    assets: &Assets,
    height: f32,
) -> Closing {
    let language = pass.language;
    ui.label(theme::heading(label::OPEN_SCENE.get(language)));
    ui.add_space(4.0);
    let PathField { path, started } = field;
    let caption = note::SEARCH_OR_TYPE.get(language);
    caption_field(ui, pass, "dialog/path", caption, path, started, false);
    let search = fold(path.trim());
    let scenes = assets.of(AssetKind::Scene);
    let mut found = scenes
        .into_iter()
        .filter(|scene| fold(&scene.path).contains(&search))
        .peekable();
    // Enter takes the only one that is left to choose from, or what was typed.
    let first = found.peek().map(|scene| scene.path.clone());
    // As the whole list needs, so that a search does not make the dialog jump.
    let lines = assets.of(AssetKind::Scene).len() as f32;
    let height = height.min((lines * (theme::ROW + 4.0)).max(120.0));
    let mut chosen = None;
    ui.add_space(4.0);
    ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if first.is_none() {
                let text = note::NOTHING_FOUND.get(language);
                hierarchy::nothing(ui, Icon::Search, text, "");
            }
            for scene in found {
                let size = texts::size(language, scene.bytes);
                // What Enter would open.
                let next = !search.is_empty() && first.as_ref() == Some(&scene.path);
                let response = scene_line(ui, &scene.path, &size, next);
                pass.mark(ui, &format!("dialog/scene/{}", scene.path), &response);
                if response.clicked() {
                    chosen = Some(scene.path.clone());
                }
            }
        });
    let answer = buttons(ui, pass, label::OPEN.get(language), !search.is_empty());
    let open = |path| {
        Some(Some(Edit::Open {
            path,
            discard: false,
        }))
    };
    if let Some(path) = chosen {
        return open(path);
    }
    match answer? {
        true => open(first.unwrap_or_else(|| path.trim().to_owned())),
        false => Some(None),
    }
}

/// A scene to open: its name, its folder and something at the right.
pub fn scene_line(ui: &mut Ui, path: &str, right: &str, chosen: bool) -> Response {
    let size = vec2(ui.available_width(), 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if chosen || response.hovered() || response.has_focus() {
        let fill = if chosen {
            theme::SELECTED
        } else {
            theme::HOVERED
        };
        ui.painter().rect_filled(rect, theme::RADIUS, fill);
    }
    let (icon, color) = icons::SCENE;
    let at = pos2(rect.left() + 17.0, rect.center().y);
    icons::paint(ui.painter(), icon, at, 18.0, color);
    let small = || theme::font(theme::SMALL);
    let at = pos2(rect.right() - 10.0, rect.center().y);
    let end = ui
        .painter()
        .text(at, egui::Align2::RIGHT_CENTER, right, small(), theme::WEAK);
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let left = rect.left() + 34.0;
    let place = |from: f32| {
        let to = pos2(end.left() - 12.0, rect.bottom());
        Rect::from_min_max(pos2(from, rect.top()), to)
    };
    let font = theme::font(theme::BODY);
    let after = widgets::line(ui, place(left), name, font, theme::BRIGHT);
    if place(after + 10.0).width() > 40.0 {
        widgets::folder(ui, place(after + 10.0), folder, small(), theme::WEAK);
    }
    response
}

/// Creates one of these in the middle of the view, with the name of its kind.
pub fn create_now(pass: &mut Pass<'_>, template: Template) {
    let at = middle(pass);
    pass.command(Command::Create {
        id: None,
        name: texts::template(template).get(pass.language).to_owned(),
        parent: None,
        components: template.components(at),
    });
}

/// Where what is created without a parent starts.
fn middle(pass: &Pass<'_>) -> Vec3 {
    if pass.view.min_element() <= 0.0 {
        return Vec3::ZERO;
    }
    let editor = &pass.editor;
    editor.place_at(None, pass.view, editor.snap(false))
}

/// A tile with a large sign, to start an entity from.
fn template_tile(ui: &mut Ui, template: Template, label: &str, width: f32, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 62.0), Sense::click());
    let fill = match (on, response.hovered()) {
        (true, _) => theme::SELECTED,
        (false, true) => theme::HOVERED,
        _ => theme::BUTTON,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, theme::LARGE_RADIUS, fill);
    if on || response.has_focus() {
        let stroke = Stroke::new(1.0, theme::ACCENT);
        painter.rect_stroke(rect, theme::LARGE_RADIUS, stroke, StrokeKind::Inside);
    }
    let (icon, color) = icons::of_template(template);
    icons::paint(painter, icon, rect.center() - vec2(0.0, 9.0), 24.0, color);
    let at = pos2(rect.center().x, rect.bottom() - 14.0);
    let color = if on { theme::BRIGHT } else { theme::TEXT };
    let font = theme::font(theme::BODY);
    painter.text(at, egui::Align2::CENTER_CENTER, label, font, color);
    response
}

impl NewMaterial {
    fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) -> Closing {
        let language = pass.language;
        ui.label(theme::heading(label::NEW_MATERIAL.get(language)));
        ui.label(theme::small(note::NEW_MATERIAL_HELP.get(language)));
        ui.add_space(4.0);
        ui.label(theme::small(label::START_FROM.get(language)));
        let all = material::textures();
        let options: Vec<(String, &str, usize)> = all
            .iter()
            .enumerate()
            .map(|(at, (name, texture))| {
                let label = texts::texture(texture).get(language);
                (format!("new-material/{name}"), label, at)
            })
            .collect();
        let mut now = all.iter().position(|(_, texture)| *texture == self.texture);
        for line in options.chunks(4) {
            let line: Vec<_> = line
                .iter()
                .map(|(mark, label, at)| (mark.as_str(), *label, Some(*at)))
                .collect();
            if let Some(at) = widgets::choices(ui, pass, &line, now) {
                now = at;
                // Back to the path, to go on typing.
                self.started = false;
            }
        }
        if let Some((_, texture)) = now.and_then(|at| all.into_iter().nth(at)) {
            self.texture = texture;
        }
        ui.add_space(4.0);
        if !self.named {
            // It follows the kind and the language.
            let folder = label::MATERIALS.get(language).to_lowercase();
            let name = texts::texture(&self.texture).get(language).to_lowercase();
            self.path = pass.editor.free_material(&format!("{folder}/{name}"));
        }
        let Self { path, started, .. } = self;
        let caption = label::PATH.get(language);
        if caption_field(ui, pass, "dialog/path", caption, path, started, false) {
            self.named = true;
        }
        ui.label(theme::small(note::MATERIAL_PATH_HELP.get(language)));
        let name = self.path.trim();
        let whole = !name.is_empty() && !name.ends_with('/');
        let path = with_material_extension(name);
        let refused = match pass.editor.project().writable_material(&path) {
            _ if !whole => None,
            Err(error) => Some(texts::project_error(language, &error)),
            Ok(file) => file
                .exists()
                .then(|| texts::material_already_there(language, &path)),
        };
        if let Some(text) = &refused {
            let label = ui.label(RichText::new(text).size(theme::SMALL).color(theme::ERROR));
            pass.mark(ui, "dialog/error", &label);
        }
        let ready = whole && refused.is_none();
        let answer = buttons(ui, pass, label::CREATE.get(language), ready)?;
        let material = material::with_texture(&MaterialFile::default(), self.texture.clone());
        Some(answer.then_some(Edit::NewMaterial { path, material }))
    }
}

impl Create {
    fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) -> Closing {
        let language = pass.language;
        ui.label(theme::heading(label::CREATE_ENTITY.get(language)));
        ui.add_space(4.0);
        ui.label(theme::small(label::START_FROM.get(language)));
        let gap = ui.spacing().item_spacing.x;
        let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
        for line in pass.editor.templates().chunks(3) {
            ui.horizontal(|ui| {
                for &template in line {
                    let label = texts::template(template).get(language);
                    let chosen = self.template == template;
                    let response = template_tile(ui, template, label, width, chosen)
                        .on_hover_text(texts::template_help(template).get(language));
                    pass.mark(ui, &format!("create/{}", template.name()), &response);
                    if response.clicked() {
                        self.template = template;
                        // Back to the name, to go on typing.
                        self.started = false;
                    }
                }
            });
        }
        ui.add_space(4.0);
        if !self.named {
            // It follows the template and the language.
            texts::template(self.template)
                .get(language)
                .clone_into(&mut self.name);
        }
        let Self { name, started, .. } = self;
        let caption = label::NAME.get(language);
        if caption_field(ui, pass, "create/name", caption, name, started, true) {
            self.named = true;
        }

        // A child starts where its parent is.
        let at = match self.parent {
            Some(_) => Vec3::ZERO,
            None => middle(pass),
        };
        let mut components = self.template.components(at);
        if self.parent.is_some() {
            for data in &mut components {
                if let ComponentData::Transform(transform) = data {
                    transform.position = [0.0; 3];
                }
            }
        }
        let command = Command::Create {
            id: None,
            name: self.name.trim().to_owned(),
            parent: self.parent.clone(),
            components,
        };
        // On a copy, which tells the id and what would be refused.
        let tried = pass.editor.document().clone().apply(command.clone());
        match &tried {
            Ok(outcome) => {
                let id = outcome.changed.first().map_or("", String::as_str);
                let label = ui.label(theme::small(texts::future_id(language, id)));
                pass.mark(ui, "create/id", &label);
            }
            Err(errors) => {
                let texts = errors
                    .0
                    .iter()
                    .map(|error| texts::problem(language, &error.problem));
                let texts: Vec<String> = texts.collect();
                let text = RichText::new(texts.join("\n"))
                    .size(theme::SMALL)
                    .color(theme::ERROR);
                let label = ui.label(text);
                pass.mark(ui, "create/error", &label);
            }
        }
        ui.add_space(4.0);
        ui.label(theme::small(label::PARENT.get(language)));
        let parent = self.parent.as_deref();
        let width = ui.available_width();
        let chosen = inspector::choose_parent(ui, pass, "create/parent", parent, None, width);
        if let Some(parent) = chosen {
            self.parent = parent;
        }
        let answer = buttons(ui, pass, label::CREATE.get(language), tried.is_ok())?;
        Some(answer.then_some(Edit::Command(command)))
    }
}

fn shortcuts(ui: &mut Ui, pass: &mut Pass<'_>) -> Closing {
    let language = pass.language;
    let title = ui.label(theme::heading(label::SHORTCUTS.get(language)));
    pass.mark(ui, "dialog/title", &title);
    ui.add_space(theme::S2);
    // The button below it is always in sight.
    let height = (ui.ctx().content_rect().height() - 190.0).clamp(80.0, 580.0);
    ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let half = (ui.available_width() - theme::S5) / 2.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::S5;
                ui.vertical(|ui| {
                    ui.set_width(half);
                    let mut told: Vec<Act> = Vec::new();
                    for shortcut in &SHORTCUTS {
                        if told.contains(&shortcut.act) {
                            continue;
                        }
                        let heads = [
                            (Act::New, label::FILE),
                            (Act::Undo, label::EDIT),
                            (Act::Frame, label::VIEW),
                        ];
                        let head = heads.iter().find(|(act, _)| *act == shortcut.act);
                        if let Some((_, head)) = head {
                            caption(ui, head.get(language));
                        }
                        told.push(shortcut.act);
                        let keys = shortcut.act.keys().next().unwrap_or_default();
                        key_line(ui, keys, texts::act_name(shortcut.act).get(language));
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(half);
                    caption(ui, label::IN_THE_VIEW.get(language));
                    let mut last = None;
                    let keys: &[(Text, Text)] = if pass.editor.is_flat() {
                        &texts::VIEW_KEYS_FLAT
                    } else {
                        &texts::VIEW_KEYS
                    };
                    for (keys, text) in keys {
                        last = Some(key_line(ui, keys.get(language), text.get(language)));
                    }
                    if let Some(last) = last {
                        pass.mark(ui, "dialog/last", &last);
                    }
                });
            });
        });
    ui.add_space(theme::S3);
    let mut closing = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), theme::ROW),
        Layout::right_to_left(Align::Center),
        |ui| {
            let close = label::CLOSE.get(language);
            let close = widgets::wide_button(ui, None, close, true, false, None);
            pass.mark(ui, "dialog/cancel", &close);
            if close.clicked() {
                closing = Some(None);
            }
        },
    );
    closing
}

fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(theme::S3);
    ui.label(theme::title(text));
    ui.add_space(theme::S1);
}

/// What something does, and at the right the keys for it, each as a key.
fn key_line(ui: &mut Ui, keys: &str, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let mut right = rect.right();
    let painter = ui.painter();
    for key in keys.split('+').rev() {
        let font = theme::font(theme::SMALL);
        let galley = painter.layout_no_wrap(key.trim().to_owned(), font, theme::TEXT);
        let size = vec2(galley.size().x + 12.0, 20.0);
        let min = pos2(right - size.x, rect.center().y - 10.0);
        let cap = Rect::from_min_size(min, size);
        painter.rect_filled(cap.translate(vec2(0.0, 1.0)), 4.0, theme::PRESSED);
        painter.rect_filled(cap, 4.0, theme::BUTTON);
        painter.galley(cap.center() - galley.size() / 2.0, galley, theme::TEXT);
        right = cap.left() - theme::S1;
    }
    let place = Rect::from_min_max(rect.min, pos2(right - theme::S2, rect.bottom()));
    widgets::line(ui, place, text, theme::font(theme::BODY), theme::WEAK);
    response
}

/// The search for a new version of the editor, in one dialog from start to end.
fn update(ctx: &egui::Context, pass: &mut Pass<'_>, updating: &Updating) {
    let language = pass.language;
    let (icon, color, title) = match updating {
        Updating::Looking => (Icon::Info, theme::ACCENT, label::UPDATE_LOOKING),
        Updating::Current => (Icon::Good, theme::GOOD, label::UPDATE_CURRENT),
        Updating::Found(_) => (Icon::Update, theme::ACCENT, label::UPDATE_FOUND),
        Updating::Fetching(_) => (Icon::Update, theme::ACCENT, label::UPDATE_FETCHING),
        Updating::Failed(_) => (Icon::Warning, theme::WARNING, label::UPDATE_FAILED),
    };
    let shown = modal(ctx, "update").show(ctx, |ui| {
        ui.set_width(480.0);
        ui.horizontal_top(|ui| {
            icons::show(ui, icon, 32.0, color);
            ui.add_space(theme::S1);
            ui.vertical(|ui| {
                ui.label(theme::heading(title.get(language)));
                about_update(ui, language, updating);
            });
        });
        ui.add_space(theme::S4);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), theme::ROW),
            Layout::right_to_left(Align::Center),
            |ui| {
                let mut option = |ui: &mut Ui, name: &str, label: Text, main: bool| {
                    let label = label.get(language);
                    let response = widgets::wide_button(ui, None, label, true, main, None);
                    pass.mark(ui, &format!("update/{name}"), &response);
                    response.clicked()
                };
                let mut edit = None;
                if matches!(updating, Updating::Found(_)) {
                    if option(ui, "now", label::UPDATE_NOW, true) {
                        edit = Some(Edit::Update { discard: false });
                    }
                    if option(ui, "later", label::UPDATE_LATER, false) {
                        edit = Some(Edit::LeaveUpdate);
                    }
                    if option(ui, "skip", label::UPDATE_SKIP, false) {
                        edit = Some(Edit::SkipUpdate);
                    }
                } else if !matches!(updating, Updating::Fetching(_))
                    && option(ui, "close", label::CLOSE, false)
                {
                    edit = Some(Edit::LeaveUpdate);
                }
                pass.edits.extend(edit);
            },
        );
    });
    if shown.should_close() && !matches!(updating, Updating::Fetching(_)) {
        pass.edits.push(Edit::LeaveUpdate);
    }
}

fn about_update(ui: &mut Ui, language: Language, updating: &Updating) {
    let this = env!("CARGO_PKG_VERSION");
    match updating {
        Updating::Looking => {
            ui.spinner();
        }
        Updating::Current => {
            ui.label(texts::version(language, this));
        }
        Updating::Found(release) => {
            let new = release.number.to_string();
            ui.label(theme::small(texts::versions(language, this, &new)));
            ui.add_space(theme::S2);
            // As long as whoever published it wanted.
            let height = (ui.ctx().content_rect().height() - 280.0).clamp(60.0, 260.0);
            ScrollArea::vertical().max_height(height).show(ui, |ui| {
                ui.label(release.notes.get(language));
            });
            ui.add_space(theme::S2);
            ui.label(theme::small(note::UPDATE_HOW.get(language)));
        }
        Updating::Fetching(_) => {
            ui.label(note::UPDATE_FETCHING.get(language));
            ui.add_space(theme::S2);
            ui.spinner();
        }
        Updating::Failed(why) => {
            ui.label(why.get(language));
        }
    }
}

fn ask(ctx: &egui::Context, pass: &mut Pass<'_>, dialog: &mut Option<Dialog>, question: &Question) {
    let language = pass.language;
    let title = match question {
        Question::Unsaved { .. } => label::UNSAVED_TITLE.get(language),
        Question::Replace { .. } => label::REPLACE_TITLE.get(language),
        Question::Comments { .. } => label::COMMENTS_TITLE.get(language),
    };
    let shown = modal(ctx, "question").show(ctx, |ui| {
        ui.set_width(480.0);
        ui.horizontal_top(|ui| {
            icons::show(ui, Icon::Warning, 32.0, theme::WARNING);
            ui.add_space(theme::S1);
            ui.vertical(|ui| {
                ui.label(theme::heading(title));
                ui.label(texts::question(language, question));
            });
        });
        ui.add_space(theme::S4);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), theme::ROW),
            Layout::right_to_left(Align::Center),
            |ui| answers(ui, pass, dialog, question),
        );
    });
    if shown.should_close() {
        pass.edits.push(Edit::Answer(Answer::No));
    }
}

/// From the right: what loses nothing comes first.
fn answers(ui: &mut Ui, pass: &mut Pass<'_>, dialog: &mut Option<Dialog>, question: &Question) {
    let language = pass.language;
    let has_file = pass.editor.document().path().is_some();
    let mut option = |ui: &mut Ui, name: &str, label: &str, main: bool| {
        let response = widgets::wide_button(ui, None, label, true, main, None);
        pass.mark(ui, &format!("question/{name}"), &response);
        response.clicked()
    };
    let mut answer = None;
    let mut save_as = false;
    let lose = match question {
        Question::Unsaved { .. } => label::DISCARD.get(language),
        Question::Replace { .. } => label::REPLACE.get(language),
        Question::Comments { .. } => label::SAVE_ANYWAY.get(language),
    };
    if matches!(question, Question::Unsaved { .. }) {
        // Without a file there is a path to give before.
        if !has_file {
            save_as = option(ui, "save-as", label::SAVE_AS.get(language), true);
        } else if option(ui, "save", label::SAVE.get(language), true) {
            answer = Some(Answer::Save);
        }
    }
    if option(ui, "yes", lose, false) {
        answer = Some(Answer::Yes);
    }
    if option(ui, "no", label::CANCEL.get(language), false) || save_as {
        answer = Some(Answer::No);
    }
    if save_as {
        *dialog = Some(Dialog::save_as(pass.editor));
    }
    pass.edits.extend(answer.map(Edit::Answer));
}
