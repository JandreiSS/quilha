//! The interface: panels around the picture of the scene.
//!
//! It reads the [`Editor`] and gives back the edits a person asks for. The only
//! things it changes by itself are the camera, the options and what is being
//! dragged or typed, so that the lines over the picture and the picture itself are
//! always of the same moment.

mod assets;
mod dialogs;
mod handles;
mod hierarchy;
mod icons;
mod inspector;
mod library;
mod material;
mod notices;
mod nudge;
mod start;
mod theme;
mod toolbar;
mod viewport;
mod widgets;

use std::collections::BTreeMap;

use egui::{Align, Context, Id, Key, Rect, Response, TextureId, Ui};
use quilha_engine::scene::{Command, LightStatus};

use crate::gizmo::Axes;
use crate::prefs::{PanelSizes, SCALES};
use crate::state::{Edit, Editor};
use crate::texts::{self, Language};
use crate::thumbnails::Thumbnails;
pub(crate) use icons::Icon;

/// What a frame of the interface asks for.
#[derive(Debug, Default)]
pub struct UiOutput {
    /// Hold the mouse, which is turning the camera.
    pub look: bool,
    /// Size of the picture of the scene, in pixels. `None` if there is no room.
    pub viewport: Option<(u32, u32)>,
    /// To [`Editor::perform`], in order.
    pub edits: Vec<Edit>,
}

/// The picture of the scene, as egui knows it.
#[derive(Debug, Clone, Copy)]
pub struct Picture {
    pub texture: TextureId,
    pub size: (u32, u32),
}

/// Where a control was in the last frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub rect: Rect,
    /// The part of it that can be seen. Negative if it is scrolled away.
    pub visible: Rect,
    pub enabled: bool,
}

/// The controls by stable names, such as `inspector/Transform/position/x`.
#[derive(Debug, Default)]
pub struct Marks {
    known: BTreeMap<String, Mark>,
    /// Scrolls to this one as soon as it is seen.
    reveal: Option<String>,
}

impl Marks {
    pub fn get(&self, name: &str) -> Option<&Mark> {
        self.known.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.known.keys().map(String::as_str)
    }
}

/// What the panels remember between frames.
pub struct Interface {
    marks: Marks,
    panels: Panels,
    sizes: Sizes,
    shown: Shown,
    /// Scenes of the project that were open before, by their paths from it.
    recent: Vec<String>,
    thumbnails: Thumbnails,
    /// The last notice that was seen.
    last_notice: u64,
    /// A text or a number was being typed at the end of the last frame.
    typing: bool,
    /// The field of [`Editor::typed`], as long as it has the focus.
    text_field: Option<Id>,
    seen: Seen,
}

/// What there is around the picture.
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub hierarchy: bool,
    pub inspector: bool,
    pub bottom: bool,
    pub tab: Tab,
    /// The files in lines, instead of in tiles.
    pub lines: bool,
    /// How large all of it is wanted, in percents, and the most there is room for.
    pub scale: Option<u32>,
    pub most: u32,
    /// The first screen, for as long as there is no scene.
    pub start: bool,
}

impl Shown {
    pub fn scale(&self) -> u32 {
        self.scale.unwrap_or(100)
    }

    /// The next size there is, up or down.
    fn step(&self, up: bool) -> Option<u32> {
        let now = self.scale().min(self.most);
        if up {
            let mut sizes = SCALES.into_iter();
            sizes.find(|&size| size > now && size <= self.most)
        } else {
            SCALES.into_iter().rev().find(|&size| size < now)
        }
    }
}

/// The largest size with which the panels still fit in the window.
fn most_scale(ctx: &Context) -> u32 {
    let window = ctx.content_rect().size() * ctx.zoom_factor();
    let (width, height) = crate::SMALLEST;
    let fits = |size: &u32| {
        let window = window * 100.0 / *size as f32;
        *size <= 100 || (window.x >= width as f32 - 0.5 && window.y >= height as f32 - 0.5)
    };
    SCALES.into_iter().rev().find(fits).unwrap_or(100)
}

/// Of the panel at the bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Files,
    Library,
    Notices,
}

#[derive(Default)]
struct Panels {
    hierarchy: hierarchy::Hierarchy,
    inspector: inspector::Inspector,
    assets: assets::Assets,
    library: library::Library,
    viewport: viewport::Viewport,
    dialog: Option<dialogs::Dialog>,
}

/// What takes long to find out, until something changes.
#[derive(Default)]
struct Seen {
    key: Option<(u64, Option<std::path::PathBuf>)>,
    /// The scene was never written.
    no_file: bool,
    light: Option<LightStatus>,
}

/// What the panels work on during a frame.
pub(crate) struct Pass<'a> {
    pub editor: &'a mut Editor,
    pub marks: &'a mut Marks,
    pub edits: Vec<Edit>,
    /// Asked for by a button, a menu or a key.
    pub acts: Vec<Act>,
    /// A model to put in the middle of the picture, from the list of files.
    pub place: Option<String>,
    /// For a new material, which is asked by the list of files.
    pub new_material: bool,
    /// The field of [`Editor::typed`], as long as it has the focus.
    pub text_field: Option<Id>,
    pub no_file: bool,
    pub light: LightStatus,
    /// The keys are for the scene, and not for a field, a dialog or a menu.
    pub keys: bool,
    /// The same for the whole frame.
    pub language: Language,
    pub shown: &'a mut Shown,
    pub recent: &'a [String],
    pub thumbnails: &'a mut Thumbnails,
    /// There is only the first screen.
    pub starting: bool,
    /// The picture of the scene, in points.
    pub view: quilha_engine::glam::Vec2,
}

impl Pass<'_> {
    /// Gives a control its name.
    pub fn mark(&mut self, ui: &Ui, name: &str, response: &Response) {
        self.mark_rect(ui, name, response.rect, response.enabled());
    }

    pub fn mark_rect(&mut self, ui: &Ui, name: &str, rect: Rect, enabled: bool) {
        if self.marks.reveal.as_deref() == Some(name) {
            self.marks.reveal = None;
            let animation = egui::style::ScrollAnimation::none();
            ui.scroll_to_rect_animation(rect, Some(Align::Center), animation);
        }
        let mark = Mark {
            rect,
            visible: rect.intersect(ui.clip_rect()),
            enabled,
        };
        self.marks.known.insert(name.to_owned(), mark);
    }

    pub fn command(&mut self, command: Command) {
        self.edits.push(Edit::Command(command));
    }
}

/// What a button and a key both do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    New,
    /// A new 2D scene.
    NewFlat,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Create,
    Duplicate,
    Delete,
    Rename,
    Frame,
    /// The other axes for the handles.
    Axes,
    /// The interface.
    Larger,
    Smaller,
    NormalSize,
    Play,
    Escape,
    Shortcuts,
    Update,
}

struct Shortcut {
    act: Act,
    key: Key,
    ctrl: bool,
    shift: bool,
    /// As written in the tips and in the list.
    text: &'static str,
}

const fn shortcut(act: Act, key: Key, ctrl: bool, shift: bool, text: &'static str) -> Shortcut {
    Shortcut {
        act,
        key,
        ctrl,
        shift,
        text,
    }
}

/// The first of each act is the one to teach.
const SHORTCUTS: [Shortcut; 21] = [
    shortcut(Act::New, Key::N, true, false, "Ctrl+N"),
    shortcut(Act::Open, Key::O, true, false, "Ctrl+O"),
    shortcut(Act::Save, Key::S, true, false, "Ctrl+S"),
    shortcut(Act::SaveAs, Key::S, true, true, "Ctrl+Shift+S"),
    shortcut(Act::Undo, Key::Z, true, false, "Ctrl+Z"),
    shortcut(Act::Redo, Key::Y, true, false, "Ctrl+Y"),
    shortcut(Act::Redo, Key::Z, true, true, "Ctrl+Shift+Z"),
    shortcut(Act::Duplicate, Key::D, true, false, "Ctrl+D"),
    shortcut(Act::Delete, Key::Delete, false, false, "Delete"),
    shortcut(Act::Rename, Key::F2, false, false, "F2"),
    shortcut(Act::Frame, Key::F, false, false, "F"),
    shortcut(Act::Axes, Key::X, false, false, "X"),
    shortcut(Act::Larger, Key::Equals, true, false, "Ctrl+="),
    shortcut(Act::Larger, Key::Plus, true, false, "Ctrl++"),
    shortcut(Act::Larger, Key::Plus, true, true, "Ctrl++"),
    shortcut(Act::Smaller, Key::Minus, true, false, "Ctrl+-"),
    shortcut(Act::NormalSize, Key::Num0, true, false, "Ctrl+0"),
    shortcut(Act::Escape, Key::Escape, false, false, "Esc"),
    shortcut(Act::Play, Key::F5, false, false, "F5"),
    shortcut(Act::Shortcuts, Key::F1, false, false, "F1"),
    shortcut(Act::Create, Key::A, false, true, "Shift+A"),
];

impl Act {
    fn keys(self) -> impl Iterator<Item = &'static str> {
        SHORTCUTS
            .iter()
            .filter(move |shortcut| shortcut.act == self)
            .map(|shortcut| shortcut.text)
    }

    /// What it does, and the key that does it.
    fn tip(self, language: Language) -> String {
        let text = texts::act(self).get(language);
        match self.keys().next() {
            Some(keys) => format!("{text} ({keys})"),
            None => text.to_owned(),
        }
    }

    /// Whether it would do something now.
    fn applies(self, pass: &Pass<'_>) -> bool {
        let editor = &pass.editor;
        match self {
            Self::Save => {
                // Typed in this same frame.
                let typed = |edit: &Edit| matches!(edit, Edit::Type { .. } | Edit::Draft { .. });
                editor.has_unsaved() || pass.no_file || pass.edits.iter().any(typed)
            }
            Self::Undo => editor.can_undo() || editor.draft().is_some() || editor.typed().is_some(),
            Self::Redo => editor.can_redo(),
            Self::Duplicate | Self::Delete | Self::Rename => editor.selection().is_some(),
            Self::Frame => !editor.document().entities().is_empty(),
            Self::Larger | Self::Smaller => pass.shown.step(self == Self::Larger).is_some(),
            Self::NormalSize => pass.shown.scale() != 100,
            Self::Play => !editor.is_playing(),
            _ => true,
        }
    }

    /// Whether its key works in the middle of a text, which is committed first.
    /// The others would be of the text, or take it by surprise.
    fn while_typing(self) -> bool {
        matches!(
            self,
            Self::New | Self::NewFlat | Self::Open | Self::Save | Self::SaveAs | Self::Play
        )
    }
}

/// What a person made of the size of a panel.
#[derive(Default)]
struct PanelSize {
    chosen: Option<f32>,
}

impl PanelSize {
    /// Where a panel starts and how far it goes: how much is wanted, how little it
    /// can do with and the part of the window that it may take, so that there is
    /// always room for the scene.
    fn range(
        &self,
        whole: f32,
        wanted: f32,
        least: f32,
        part: f32,
        most: f32,
    ) -> (f32, egui::Rangef) {
        let most = (whole * most).max(least);
        let size = self.chosen.unwrap_or(wanted.min(whole * part));
        (size.clamp(least, most), egui::Rangef::new(least, most))
    }

    /// `name` is the one of the panel, which was shown in `ui`.
    fn follow(&mut self, ui: &Ui, name: &str, size: f32) {
        // Else it is the window or what is inside of it that changed.
        let edge = panel_id(ui, name).with("__resize");
        let ctx = ui.ctx();
        if ctx.is_being_dragged(edge) || ctx.drag_stopped_id() == Some(edge) {
            self.chosen = Some(size);
        }
    }
}

fn panel_id(ui: &Ui, name: &str) -> egui::Id {
    ui.scope_id().with_salt(egui::IdSalt::new(name))
}

#[derive(Default)]
struct Sizes {
    /// The window that they were made for.
    window: egui::Vec2,
    hierarchy: PanelSize,
    inspector: PanelSize,
    bottom: PanelSize,
}

impl Interface {
    /// Also sets the colors and the font of `ctx`.
    pub fn new(ctx: &Context) -> Self {
        theme::apply(ctx);
        // The camera moves once per frame, whatever the panels need to settle.
        ctx.options_mut(|options| {
            options.max_passes = std::num::NonZeroUsize::MIN;
            // There are only some sizes, and they are remembered.
            options.zoom_with_keyboard = false;
        });
        Self {
            marks: Marks::default(),
            panels: Panels::default(),
            sizes: Sizes::default(),
            shown: Shown {
                hierarchy: true,
                inspector: true,
                bottom: true,
                tab: Tab::Files,
                lines: false,
                scale: None,
                most: 100,
                start: true,
            },
            recent: Vec::new(),
            thumbnails: Thumbnails::default(),
            last_notice: 0,
            typing: false,
            text_field: None,
            seen: Seen::default(),
        }
    }

    /// The sizes that a person gave to the panels.
    pub fn panel_sizes(&self) -> PanelSizes {
        PanelSizes {
            hierarchy: self.sizes.hierarchy.chosen,
            inspector: self.sizes.inspector.chosen,
            bottom: self.sizes.bottom.chosen,
            hide_hierarchy: !self.shown.hierarchy,
            hide_inspector: !self.shown.inspector,
            hide_bottom: !self.shown.bottom,
            files_in_lines: self.shown.lines,
            scale: self.shown.scale,
        }
    }

    /// Only before the first frame: then the panels have theirs.
    pub fn set_panel_sizes(&mut self, sizes: PanelSizes) {
        self.sizes.hierarchy.chosen = sizes.hierarchy;
        self.sizes.inspector.chosen = sizes.inspector;
        self.sizes.bottom.chosen = sizes.bottom;
        self.shown.hierarchy = !sizes.hide_hierarchy;
        self.shown.inspector = !sizes.hide_inspector;
        self.shown.bottom = !sizes.hide_bottom;
        self.shown.lines = sizes.files_in_lines;
        self.shown.scale = sizes.scale;
    }

    /// The scenes to offer, by their whole paths. Others than the ones of the
    /// project are left out.
    pub fn set_recent(&mut self, editor: &Editor, paths: &[String]) {
        let Some(root) = root_of(editor) else {
            return;
        };
        let inside = |path: &String| {
            let path = std::fs::canonicalize(path).ok()?;
            let path = path.strip_prefix(&root).ok()?;
            Some(path.to_str()?.replace('\\', "/"))
        };
        self.recent = paths.iter().filter_map(inside).collect();
    }

    /// Draws the models and scenes of the list of files, and keeps the pictures in
    /// `cache`.
    pub fn draw_thumbnails(&mut self, cache: Option<std::path::PathBuf>) {
        self.thumbnails = Thumbnails::on(cache);
    }

    /// Letters as the ones of the system, instead of the same everywhere.
    pub fn use_system_fonts(ctx: &Context) {
        theme::set_fonts(ctx, theme::Fonts::System);
    }

    /// Whether pictures of the files in sight are being drawn.
    pub fn is_drawing_thumbnails(&self) -> bool {
        self.thumbnails.is_waiting()
    }

    /// Where each control was in the last frame.
    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    /// Whether the list of files is about to change.
    pub fn is_busy(&self) -> bool {
        self.panels.assets.is_looking()
    }

    /// Whether a file of animations is being read.
    pub fn is_reading(&self) -> bool {
        self.panels.library.is_reading()
    }

    /// Scrolls to a control in the next frame.
    pub fn reveal(&mut self, name: &str) {
        self.marks.reveal = Some(name.to_owned());
    }

    /// Draws everything. `picture` is the last one of the scene.
    pub fn show(&mut self, ui: &mut Ui, editor: &mut Editor, picture: Option<Picture>) -> UiOutput {
        self.look_again(editor);
        self.marks.known.clear();
        self.shown.most = most_scale(ui.ctx());
        let language = editor.language;
        self.tell(editor);
        let starting = self.shown.start && is_blank(editor);
        let mut pass = Pass {
            editor,
            marks: &mut self.marks,
            edits: Vec::new(),
            acts: Vec::new(),
            place: None,
            new_material: false,
            text_field: self.text_field,
            no_file: self.seen.no_file,
            light: self.seen.light.unwrap_or(LightStatus::NotUsed),
            keys: false,
            language,
            shown: &mut self.shown,
            recent: &self.recent,
            thumbnails: &mut self.thumbnails,
            starting,
            view: self.panels.viewport.size(),
        };
        let panels = &mut self.panels;
        let asking = panels.dialog.is_some()
            || pass.editor.question().is_some()
            || pass.editor.updating().is_some();
        let menu = egui::Popup::is_any_open(ui.ctx());
        // What is being dragged is not to be deleted, copied or left behind.
        let dragging = ui.ctx().dragged_id().is_some() || panels.viewport.is_pulling();
        // These work from anywhere, and the menu or the color is done with.
        let mut close = false;
        if menu && !(asking || dragging) {
            let acts = pressed(ui.ctx()).into_iter();
            pass.acts.extend(acts.filter(|act| act.while_typing()));
            close = !pass.acts.is_empty();
            if close && let Some(id) = ui.memory(|memory| memory.focused()) {
                // What is typed there is settled while it is still shown.
                ui.memory_mut(|memory| memory.surrender_focus(id));
            }
        }
        if !(asking || menu || panels.viewport.is_flying()) {
            let typing = self.typing;
            pass.keys = !typing && !dragging;
            pass.acts
                .extend(pressed(ui.ctx()).into_iter().filter(|act| {
                    (!typing || act.while_typing()) && (!dragging || *act == Act::Escape)
                }));
        }

        // From outside of the window. They wait for the answer to a question.
        let dropped = ui.input(|input| input.raw.dropped_files.clone());
        let dropped = dropped.iter().map(|file| file.path().to_owned());
        panels.library.dropped.extend(dropped);
        if !asking {
            for file in std::mem::take(&mut panels.library.dropped) {
                pass.edits.push(Edit::Import { file });
                pass.shown.bottom = true;
                pass.shown.tab = Tab::Library;
            }
        }
        panels.library.follow(ui, &pass, &mut panels.assets);
        let time = ui.input(|input| input.time);
        panels.assets.look(pass.editor.project(), time);
        let busy = dragging || panels.viewport.is_flying();
        pass.thumbnails.begin(ui.ctx(), pass.editor.project(), busy);
        toolbar::show(ui, &mut pass, &panels.assets);
        notices::conflict(ui, &mut pass);
        let mut output = UiOutput::default();
        if starting {
            start::show(ui, &mut pass, &panels.assets);
        } else {
            toolbar::status(ui, &mut pass, panels.viewport.hint());
            around(ui, &mut pass, panels, &mut self.sizes);
            if pass.edits.contains(&Edit::Cancel) {
                // Esc was for what a panel had in its hands, and not for the selection.
                pass.acts.retain(|act| *act != Act::Escape);
            }
            let small = |edit: &Edit| {
                matches!(
                    edit,
                    Edit::Draft { .. } | Edit::DraftMaterial(_) | Edit::Commit | Edit::Cancel
                )
            };
            if panels.viewport.is_pulling() {
                // A field that lost the focus to the handle has nothing to say about it.
                pass.edits.retain(|edit| !small(edit));
            } else if !pass.edits.is_empty() && pass.edits.iter().all(small) {
                // Now, or the lines over the picture would be a frame behind it.
                panels.viewport.settle(pass.editor);
                for edit in std::mem::take(&mut pass.edits) {
                    pass.editor.perform(edit);
                }
                ui.ctx().request_repaint();
            }
            egui::CentralPanel::no_frame()
                .frame(
                    egui::Frame::new()
                        .fill(theme::BACK)
                        .inner_margin(theme::GAP),
                )
                .show(ui, |ui| {
                    panels.viewport.show(ui, &mut pass, picture, &mut output);
                });
        }
        pass.thumbnails.end();
        if close {
            egui::Popup::close_all(ui.ctx());
        }

        // Enter, Tab, a click elsewhere or anything that takes the field away.
        if let Some(id) = pass.text_field
            && !ui.memory(|memory| memory.has_focus(id))
        {
            pass.text_field = None;
            let dropped = ui.input(|input| input.key_pressed(Key::Escape));
            pass.edits
                .push(if dropped { Edit::Cancel } else { Edit::Commit });
        }
        for act in std::mem::take(&mut pass.acts) {
            if act.applies(&pass) {
                panels.act(act, &mut pass);
            }
        }
        if pass.new_material {
            panels.dialog = Some(dialogs::Dialog::new_material());
        }
        if pass
            .edits
            .iter()
            .any(|edit| matches!(edit, Edit::OpenMaterial(_)))
        {
            // It is where it is shown.
            pass.shown.inspector = true;
        }
        dialogs::show(ui.ctx(), &mut pass, &mut panels.dialog, &panels.assets);
        let makes =
            |edit: &Edit| matches!(edit, Edit::NewMaterial { .. } | Edit::DuplicateMaterial);
        if pass.edits.iter().any(makes) {
            pass.shown.inspector = true;
            panels.assets.refresh();
        }
        self.text_field = pass.text_field;
        output.edits = pass.edits;
        self.typing = ui.ctx().text_edit_focused();
        let zoom = self.shown.scale().min(self.shown.most) as f32 / 100.0;
        // From the next frame on.
        ui.ctx().set_zoom_factor(zoom);
        output
    }

    /// Shows an error as soon as it comes.
    fn tell(&mut self, editor: &Editor) {
        let Some(newest) = editor.notices().iter().map(|notice| notice.id).max() else {
            return;
        };
        let new = |notice: &&crate::state::Notice| notice.id > self.last_notice;
        let error = |notice: crate::state::Level| notice == crate::state::Level::Error;
        if self.last_notice != newest {
            let mut fresh = editor.notices().iter().filter(new);
            if fresh.any(|notice| error(notice.level)) {
                self.shown.tab = Tab::Notices;
            }
            self.last_notice = newest;
        }
    }

    fn look_again(&mut self, editor: &Editor) {
        let path = editor.document().path().map(std::path::Path::to_owned);
        let key = Some((editor.revision(), path));
        // Saving does not change the picture, so this is not only for that key.
        if self.seen.key == key && !self.seen.no_file {
            return;
        }
        self.seen.no_file =
            editor.document().disk_state() == quilha_engine::scene::DiskState::NoFile;
        // It is about the document, which a draft is not in yet.
        let settled = editor.draft().is_none() && self.seen.key != key;
        if settled || self.seen.light.is_none() {
            self.seen.light = Some(editor.light_status());
            self.seen.key = key;
        }
    }
}

/// What is around the picture.
fn around(ui: &mut Ui, pass: &mut Pass<'_>, panels: &mut Panels, sizes: &mut Sizes) {
    let window = ui.ctx().content_rect().size();
    if sizes.window != window {
        // Panels do not grow back by themselves, after a small window.
        sizes.window = window;
        for name in ["bottom", "hierarchy", "inspector"] {
            let id = panel_id(ui, name);
            ui.data_mut(|data| data.remove::<egui::PanelState>(id));
        }
    }
    // As one surface with gaps.
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0.0, theme::BACK);
    if pass.shown.bottom {
        let (size, range) = sizes.bottom.range(window.y, 264.0, 130.0, 0.27, 0.45);
        let bottom = egui::Panel::bottom("bottom")
            .default_size(size)
            .size_range(range)
            .show_separator_line(false)
            .frame(theme::panel())
            .show(ui, |ui| {
                below(ui, pass, &mut panels.assets, &mut panels.library)
            });
        sizes
            .bottom
            .follow(ui, "bottom", bottom.response.rect.height());
    }
    if pass.shown.hierarchy {
        let (size, range) = sizes.hierarchy.range(window.x, 290.0, 180.0, 0.21, 0.28);
        let hierarchy = egui::Panel::left("hierarchy")
            .default_size(size)
            .size_range(range)
            .show_separator_line(false)
            .frame(theme::panel())
            .show(ui, |ui| {
                panels.hierarchy.show(ui, pass, &mut panels.dialog);
            });
        sizes
            .hierarchy
            .follow(ui, "hierarchy", hierarchy.response.rect.width());
    }
    if pass.shown.inspector {
        let (size, range) = sizes.inspector.range(window.x, 410.0, 320.0, 0.34, 0.38);
        let inspector = egui::Panel::right("inspector")
            .default_size(size)
            .size_range(range)
            .show_separator_line(false)
            .frame(theme::panel())
            .show(ui, |ui| {
                // Else its size follows the longest line of its texts.
                ui.take_available_width();
                panels.inspector.show(ui, pass, &panels.assets);
            });
        sizes
            .inspector
            .follow(ui, "inspector", inspector.response.rect.width());
    }
}

/// The files, the animations or the notices.
fn below(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    assets: &mut assets::Assets,
    library: &mut library::Library,
) {
    let language = pass.language;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::S1;
        let (count, worst) = notices::worst(pass.editor);
        for (name, tab, label) in [
            ("files", Tab::Files, texts::label::ASSETS),
            ("library", Tab::Library, texts::label::LIBRARY),
            ("notices", Tab::Notices, texts::label::NOTICES),
        ] {
            let on = pass.shown.tab == tab;
            let response = widgets::tab(ui, label.get(language), on);
            pass.mark(ui, &format!("bottom/{name}"), &response);
            if response.clicked() {
                pass.shown.tab = tab;
            }
            if let Some(worst) = worst
                && tab == Tab::Notices
            {
                widgets::count(ui, count, notices::sign(worst).1);
            }
        }
        ui.with_layout(
            egui::Layout::right_to_left(Align::Center),
            |ui| match pass.shown.tab {
                Tab::Files => assets.bar(ui, pass),
                Tab::Library => library.bar(ui, pass),
                Tab::Notices => notices::bar(ui, pass),
            },
        );
    });
    match pass.shown.tab {
        Tab::Files => assets.show(ui, pass),
        Tab::Library => library.show(ui, pass, assets),
        Tab::Notices => notices::show(ui, pass),
    }
}

/// Nothing was made or opened yet.
fn is_blank(editor: &Editor) -> bool {
    let document = editor.document();
    document.path().is_none()
        && document.entities().is_empty()
        && !document.can_undo()
        && !document.can_redo()
}

/// The folder of the project, as the system has it.
fn root_of(editor: &Editor) -> Option<std::path::PathBuf> {
    let inside = editor.project().writable("x.ron", "ron").ok()?;
    std::fs::canonicalize(inside.parent()?).ok()
}

/// What to click first for a control to be there: the menu or the tab it is in.
pub(crate) fn way_to(mark: &str) -> Option<String> {
    if let Some(way) = toolbar::way_to(mark) {
        return Some(way.to_owned());
    }
    if mark.starts_with("assets/") {
        return Some("bottom/files".to_owned());
    }
    if mark.starts_with("library/") {
        return Some("bottom/library".to_owned());
    }
    if mark.starts_with("notices/") {
        return Some("bottom/notices".to_owned());
    }
    for list in ["tools/snap/meters", "tools/snap/degrees"] {
        if mark.starts_with(list) && mark != list {
            return Some(list.to_owned());
        }
    }
    if mark.starts_with("tools/colliders/") {
        return Some("tools/colliders".to_owned());
    }
    if mark == "hierarchy/keep-place" {
        return Some("hierarchy/options".to_owned());
    }
    let parts: Vec<&str> = mark.split('/').collect();
    match parts[..] {
        ["inspector", kind, "remove" | "reset"] => Some(format!("inspector/{kind}/menu")),
        ["hierarchy", "options", _] => Some("hierarchy/options".to_owned()),
        _ => None,
    }
}

/// What can be reached with [`way_to`], to suggest it.
pub(crate) const BEHIND: [&str; 7] = [
    "toolbar/new",
    "toolbar/open",
    "toolbar/save-as",
    "toolbar/shortcuts",
    "toolbar/update",
    "toolbar/language",
    "toolbar/new-2d",
];

impl Panels {
    fn act(&mut self, act: Act, pass: &mut Pass<'_>) {
        use dialogs::Dialog;

        let selection = pass.editor.selection().map(str::to_owned);
        match act {
            Act::New => self.dialog = Some(Dialog::new_scene(pass.editor)),
            Act::NewFlat => self.dialog = Some(Dialog::new_flat_scene(pass.editor)),
            Act::Open => {
                self.assets.refresh();
                self.dialog = Some(Dialog::open());
            }
            Act::Save if pass.editor.document().path().is_none() => {
                self.dialog = Some(Dialog::save_as(pass.editor));
            }
            Act::Save => pass.edits.push(Edit::Save { overwrite: false }),
            Act::SaveAs => self.dialog = Some(Dialog::save_as(pass.editor)),
            Act::Undo if pass.editor.undoes_material() => pass.edits.push(Edit::UndoMaterial),
            Act::Undo => pass.command(Command::Undo),
            Act::Redo if pass.editor.redoes_material() => pass.edits.push(Edit::RedoMaterial),
            Act::Redo => pass.command(Command::Redo),
            Act::Create => self.dialog = Some(Dialog::create(None)),
            Act::Duplicate => {
                if let Some(entity) = selection {
                    pass.command(Command::Duplicate {
                        entity,
                        id: None,
                        name: None,
                    });
                }
            }
            Act::Delete => {
                if let Some(entity) = selection {
                    pass.command(Command::Delete { entity });
                }
            }
            Act::Rename => {
                pass.shown.hierarchy = true;
                self.hierarchy.rename(pass.editor);
            }
            Act::Frame => {
                let size = self.viewport.size();
                pass.editor.frame(size.x / size.y);
            }
            Act::Axes => {
                let axes = &mut pass.editor.options.axes;
                *axes = match axes {
                    Axes::Object => Axes::World,
                    Axes::World => Axes::Object,
                };
            }
            Act::Larger | Act::Smaller => {
                pass.shown.scale = pass.shown.step(act == Act::Larger).or(pass.shown.scale);
            }
            Act::NormalSize => pass.shown.scale = None,
            Act::Play => pass.edits.push(Edit::Play),
            Act::Escape => {
                if self.viewport.take_escape() {
                    return;
                }
                let editor = &pass.editor;
                let material = editor.material();
                let drafted = material.is_some_and(crate::state::OpenMaterial::is_draft);
                let waiting = editor.draft().is_some() || editor.typed().is_some();
                pass.edits.push(if waiting || drafted {
                    Edit::Cancel
                } else if material.is_some() {
                    Edit::CloseMaterial
                } else {
                    Edit::Select(None)
                });
            }
            Act::Shortcuts => self.dialog = Some(Dialog::Shortcuts),
            Act::Update => pass.edits.push(Edit::LookForUpdate),
        }
    }
}

/// What the keys of this frame ask for.
fn pressed(ctx: &Context) -> Vec<Act> {
    ctx.input(|input| {
        let events = input.events.iter().filter_map(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return None;
            };
            let act = SHORTCUTS.iter().find(|shortcut| {
                shortcut.key == *key
                    && shortcut.ctrl == modifiers.command
                    && shortcut.shift == modifiers.shift
                    && !modifiers.alt
            })?;
            let again = matches!(act.act, Act::Undo | Act::Redo);
            (!repeat || again).then_some(act.act)
        });
        events.collect()
    })
}

/// The name of an entity, or its id if it is gone.
fn name_of<'a>(editor: &'a Editor, entity: &'a str) -> &'a str {
    editor
        .document()
        .entity(entity)
        .map_or(entity, |record| record.name.as_str())
}

fn salted(parts: &[&str]) -> Id {
    Id::unique(parts)
}
