//! What has to be answered before going on: names, files and questions.

use egui::{Align, Button, Id, Key, Layout, Modal, RichText, ScrollArea, Ui, vec2};
use quilha_engine::AssetKind;
use quilha_engine::glam::{Vec2, Vec3};
use quilha_engine::scene::{Command, ComponentData};

use super::assets::Assets;
use super::{Pass, SHORTCUTS, inspector, salted, theme, widgets};
use crate::state::{Answer, Edit, Editor, Question, Template, with_extension};
use crate::texts::{self, Language, fold, label, note};

pub enum Dialog {
    New(PathField),
    Open(PathField),
    SaveAs(PathField),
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

impl Dialog {
    /// Suggests the folder of the scene that is open.
    pub fn new_scene(editor: &Editor) -> Self {
        let mut path = place(editor);
        path.truncate(path.rfind('/').map_or(0, |at| at + 1));
        Self::New(PathField {
            path,
            started: false,
        })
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
    viewport: Vec2,
) {
    if let Some(question) = pass.editor.question().cloned() {
        return ask(ctx, pass, dialog, &question);
    }
    let Some(open) = dialog else {
        return;
    };
    let width = match open {
        Dialog::Create(_) => 460.0,
        Dialog::Open(_) => 640.0,
        _ => 520.0,
    };
    // Of a list, with room for what is around it.
    let list = (ctx.content_rect().height() - 260.0).clamp(80.0, 360.0);
    let shown = modal(ctx, "dialog").show(ctx, |ui| {
        ui.set_width(width);
        match open {
            Dialog::New(field) => {
                let path = path_dialog(ui, pass, field, true);
                path.map(|answer| {
                    answer.map(|path| Edit::New {
                        path,
                        discard: false,
                    })
                })
            }
            Dialog::SaveAs(field) => {
                let path = path_dialog(ui, pass, field, false);
                path.map(|answer| {
                    answer.map(|path| Edit::SaveAs {
                        path,
                        overwrite: false,
                    })
                })
            }
            Dialog::Open(field) => open_dialog(ui, pass, field, assets, list),
            Dialog::Create(create) => create.show(ui, pass, viewport),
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
    ui.add_space(10.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), theme::ROW),
        Layout::right_to_left(Align::Center),
        |ui| {
            let button = main_button(go_on);
            let ok = ui.add_enabled(enabled, button);
            pass.mark(ui, "dialog/ok", &ok);
            let entered = enabled && ui.input(|input| input.key_pressed(Key::Enter));
            if ok.clicked() || entered {
                answer = Some(true);
            }
            let cancel = ui.button(label::CANCEL.get(language));
            pass.mark(ui, "dialog/cancel", &cancel);
            if cancel.clicked() {
                answer = Some(false);
            }
        },
    );
    answer
}

fn main_button(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(theme::BRIGHT)).fill(theme::SELECTED)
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
    is_new: bool,
) -> Option<Option<String>> {
    let language = pass.language;
    let (title, go_on) = if is_new {
        (label::NEW_SCENE.get(language), label::CREATE.get(language))
    } else {
        (label::SAVE_AS.get(language), label::SAVE.get(language))
    };
    ui.label(theme::title(title));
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
        let label = ui.label(RichText::new(text).size(13.0).color(theme::ERROR));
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
    ui.label(theme::title(label::OPEN_SCENE.get(language)));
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
    let mut chosen = None;
    ui.add_space(4.0);
    ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .auto_shrink(false)
        .show(ui, |ui| {
            if first.is_none() {
                ui.weak(note::NOTHING_FOUND.get(language));
            }
            for scene in found {
                let button = Button::selectable(false, scene.path.as_str())
                    .truncate()
                    .right_text(theme::small(texts::size(language, scene.bytes)))
                    .min_size(theme::field(ui.available_width()));
                let response = ui.add(button);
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

impl Create {
    fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, viewport: Vec2) -> Closing {
        let language = pass.language;
        ui.label(theme::title(label::CREATE_ENTITY.get(language)));
        ui.add_space(4.0);
        ui.label(theme::small(label::START_FROM.get(language)));
        let gap = ui.spacing().item_spacing.x;
        let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
        for line in Template::ALL.chunks(3) {
            ui.horizontal(|ui| {
                for &template in line {
                    let label = texts::template(template).get(language);
                    let chosen = self.template == template;
                    let button = Button::new(label)
                        .selected(chosen)
                        .min_size(vec2(width, 34.0));
                    let response = ui
                        .add(button)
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
            None if viewport.min_element() > 0.0 => {
                pass.editor
                    .place_at(None, viewport, pass.editor.snap(false))
            }
            None => Vec3::ZERO,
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
                    .size(13.0)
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
    let title = ui.label(theme::title(label::SHORTCUTS.get(language)));
    pass.mark(ui, "dialog/title", &title);
    ui.add_space(6.0);
    let line = |ui: &mut Ui, keys: &str, text: &str| {
        ui.horizontal(|ui| {
            let size = vec2(210.0, 22.0);
            let layout = Layout::left_to_right(Align::Center);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_size(size);
                ui.label(RichText::new(keys).color(theme::BRIGHT));
            });
            ui.label(text);
        })
        .response
    };
    // The button below it is always in sight.
    let height = (ui.ctx().content_rect().height() - 170.0).max(80.0);
    ScrollArea::vertical()
        .max_height(height)
        .min_scrolled_height(height)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            let mut told = Vec::new();
            for shortcut in &SHORTCUTS {
                if !told.contains(&shortcut.act) {
                    told.push(shortcut.act);
                    let keys: Vec<&str> = shortcut.act.keys().collect();
                    line(
                        ui,
                        &keys.join(note::OR.get(language)),
                        texts::act(shortcut.act).get(language),
                    );
                }
            }
            ui.add_space(8.0);
            let mut last = ui.label(theme::small(label::IN_THE_VIEW.get(language)));
            for (keys, text) in texts::VIEW_KEYS {
                last = line(ui, keys.get(language), text.get(language));
            }
            pass.mark(ui, "dialog/last", &last);
        });
    ui.add_space(10.0);
    let mut closing = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), theme::ROW),
        Layout::right_to_left(Align::Center),
        |ui| {
            let close = ui.button(label::CLOSE.get(language));
            pass.mark(ui, "dialog/cancel", &close);
            if close.clicked() {
                closing = Some(None);
            }
        },
    );
    closing
}

fn ask(ctx: &egui::Context, pass: &mut Pass<'_>, dialog: &mut Option<Dialog>, question: &Question) {
    let language = pass.language;
    let title = match question {
        Question::Unsaved { .. } => label::UNSAVED_TITLE.get(language),
        Question::Replace { .. } => label::REPLACE_TITLE.get(language),
        Question::Comments { .. } => label::COMMENTS_TITLE.get(language),
    };
    let shown = modal(ctx, "question").show(ctx, |ui| {
        ui.set_width(500.0);
        ui.label(theme::title(title));
        ui.add_space(4.0);
        ui.label(texts::question(language, question));
        ui.add_space(12.0);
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
    let mut option = |ui: &mut Ui, name: &str, button: Button<'_>| {
        let response = ui.add(button);
        pass.mark(ui, &format!("question/{name}"), &response);
        response.clicked()
    };
    let losing = |label| Button::new(RichText::new(label).color(theme::ERROR));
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
            save_as = option(ui, "save-as", main_button(label::SAVE_AS.get(language)));
        } else if option(ui, "save", main_button(label::SAVE.get(language))) {
            answer = Some(Answer::Save);
        }
    }
    if option(ui, "yes", losing(lose)) {
        answer = Some(Answer::Yes);
    }
    if option(ui, "no", Button::new(label::CANCEL.get(language))) || save_as {
        answer = Some(Answer::No);
    }
    if save_as {
        *dialog = Some(Dialog::save_as(pass.editor));
    }
    pass.edits.extend(answer.map(Edit::Answer));
}
