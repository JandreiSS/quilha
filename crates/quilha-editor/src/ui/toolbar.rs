//! The bar at the top: the menus, the scene that is open, its light and play.

use egui::containers::menu::{MenuBar, MenuButton, SubMenu};
use egui::{
    Align, Align2, Button, Color32, CornerRadius, Layout, Margin, Popup, Rect, Response, RichText,
    Sense, Ui, pos2, vec2,
};
use quilha_engine::render::{Lighting, Resolution, Upscaler};
use quilha_engine::scene::{ComponentKind, LightStatus};
use quilha_engine::{Asset, AssetKind};

use super::assets::Assets;
use super::icons::{self, Icon};
use super::widgets::{self, Item};
use super::{Act, Pass, Tab, theme};
use crate::prefs::SCALES;
use crate::state::{Colliders, Edit, Editor, Template};
use crate::texts::{self, Language, Text, label, note};

/// Of the lines of a menu.
const MENU: f32 = 264.0;
/// At the sides of the names of the menus.
const NAME: f32 = 9.0;

/// What has to be open for a control to be there, if it is not in sight by itself.
pub fn way_to(mark: &str) -> Option<&'static str> {
    let start = |start| mark.starts_with(start);
    Some(match mark {
        "toolbar/new" | "toolbar/new-2d" | "toolbar/open" | "toolbar/save-as"
        | "toolbar/recent" => "menubar/file",
        "toolbar/shortcuts" | "toolbar/update" => "menubar/help",
        "toolbar/language" => "menubar/view",
        _ if start("toolbar/language/") => "toolbar/language",
        _ if start("toolbar/recent/") => "toolbar/recent",
        "menubar/view/colliders" | "menubar/view/scale" => "menubar/view",
        _ if start("menubar/view/scale/") => "menubar/view/scale",
        _ if start("menubar/view/colliders/") => "menubar/view/colliders",
        _ if start("menubar/create/model/") => "menubar/create/model",
        _ if start("menubar/create/sprite/") => "menubar/create/sprite",
        _ if start("menubar/file/") => "menubar/file",
        _ if start("menubar/edit/") => "menubar/edit",
        _ if start("menubar/create/") => "menubar/create",
        _ if start("menubar/view/") => "menubar/view",
        _ if start("menubar/help/") => "menubar/help",
        _ => return None,
    })
}

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let frame = egui::Frame::new()
        .fill(theme::BACK)
        .inner_margin(Margin::symmetric(10, 5));
    let bar = egui::Panel::top("toolbar")
        .frame(frame)
        .show_separator_line(false);
    bar.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::S1;
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, theme::ROW), Sense::hover());
            icons::logo(ui.painter(), rect.center(), 20.0);
            ui.add_space(theme::S1);
            menus(ui, pass, assets);
            if pass.starting {
                // The rest is about a scene.
                return;
            }
            gap(ui);
            icon(ui, pass, "toolbar/save", Icon::Save, Act::Save);
            icon(ui, pass, "toolbar/undo", Icon::Undo, Act::Undo);
            icon(ui, pass, "toolbar/redo", Icon::Redo, Act::Redo);
            // What is at the right takes its place first, and the name the rest.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                panels(ui, pass);
                gap(ui);
                play(ui, pass);
                // A 2D scene has no light.
                if !pass.editor.is_flat() {
                    bake(ui, pass);
                }
                scene_name(ui, pass);
            });
        });
    });
}

fn menus(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    let names = [
        label::FILE,
        label::EDIT,
        label::CREATE,
        label::VIEW,
        label::HELP,
    ];
    let font = theme::font(theme::BODY);
    let wide = |name: &Text| {
        let text = name.get(language).to_owned();
        let galley = ui.painter().layout_no_wrap(text, font.clone(), theme::TEXT);
        galley.size().x + 2.0 * NAME
    };
    // It would take all the width that there is.
    let width: f32 = names.iter().map(wide).sum();
    let layout = Layout::left_to_right(Align::Center);
    ui.allocate_ui_with_layout(vec2(width.ceil(), theme::ROW), layout, |ui| {
        bar(ui, pass, assets);
    });
}

fn bar(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    let style = |style: &mut egui::Style| {
        egui::containers::menu::menu_style(style);
        style.spacing.button_padding = vec2(NAME, 4.0);
    };
    MenuBar::new().style(style).ui(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        menu(ui, pass, "file", label::FILE, file);
        menu(ui, pass, "edit", label::EDIT, edit);
        menu(ui, pass, "create", label::CREATE, |ui, pass| {
            create(ui, pass, assets);
        });
        menu(ui, pass, "view", label::VIEW, view);
        menu(ui, pass, "help", label::HELP, |ui, pass| {
            act_item(
                ui,
                pass,
                "toolbar/shortcuts",
                Icon::Keyboard,
                label::SHORTCUTS,
                Act::Shortcuts,
            );
            act_item(
                ui,
                pass,
                "toolbar/update",
                Icon::Update,
                label::LOOK_FOR_UPDATE,
                Act::Update,
            );
            ui.separator();
            let version = env!("CARGO_PKG_VERSION");
            let text = theme::small(texts::version(language, version));
            egui::Frame::new()
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| ui.label(text));
        });
    });
}

fn menu(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    name: &str,
    label: Text,
    contents: impl FnOnce(&mut Ui, &mut Pass<'_>),
) {
    let button = Button::new(label.get(pass.language)).min_size(vec2(0.0, theme::ROW));
    let (response, _) = MenuButton::from_button(button).ui(ui, |ui| {
        ui.set_width(MENU);
        ui.spacing_mut().item_spacing.y = 1.0;
        contents(ui, pass);
    });
    pass.mark(ui, &format!("menubar/{name}"), &response);
}

/// A menu inside of another. `item` opens it.
fn submenu(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    item: Item<'_>,
    contents: impl FnOnce(&mut Ui, &mut Pass<'_>),
) -> Response {
    let item = Item { more: true, ..item };
    let response = item.show(ui, pass, mark);
    SubMenu::new().show(ui, &response, |ui| {
        ui.set_width(MENU);
        ui.spacing_mut().item_spacing.y = 1.0;
        contents(ui, pass);
    });
    response
}

/// A line of a menu for an act, off when the act would do nothing.
pub fn act_item(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, icon: Icon, label: Text, act: Act) {
    let item = Item {
        keys: act.keys().next().unwrap_or_default(),
        enabled: act.applies(pass),
        ..Item::new(icon, label.get(pass.language))
    };
    let tip = texts::act(act).get(pass.language);
    if item.show(ui, pass, mark).on_hover_text(tip).clicked() {
        pass.acts.push(act);
    }
}

fn file(ui: &mut Ui, pass: &mut Pass<'_>) {
    act_item(
        ui,
        pass,
        "toolbar/new",
        Icon::New,
        label::NEW_ITEM,
        Act::New,
    );
    act_item(
        ui,
        pass,
        "toolbar/new-2d",
        Icon::New,
        label::NEW_FLAT_ITEM,
        Act::NewFlat,
    );
    act_item(
        ui,
        pass,
        "toolbar/open",
        Icon::Open,
        label::OPEN_ITEM,
        Act::Open,
    );
    let recent = pass.recent;
    let item = Item {
        enabled: !recent.is_empty(),
        ..Item::new(Icon::Recent, label::RECENT.get(pass.language))
    };
    submenu(ui, pass, "toolbar/recent", item, |ui, pass| {
        ui.set_width(340.0);
        for (index, path) in recent.iter().enumerate() {
            let (icon, color) = icons::SCENE;
            let item = Item {
                icon: Some((icon, color)),
                ..Item::new(icon, path)
            };
            let mark = format!("toolbar/recent/{index}");
            if item.show(ui, pass, &mark).clicked() {
                open(pass, path);
            }
        }
    });
    ui.separator();
    act_item(
        ui,
        pass,
        "menubar/file/save",
        Icon::Save,
        label::SAVE,
        Act::Save,
    );
    act_item(
        ui,
        pass,
        "toolbar/save-as",
        Icon::SaveAs,
        label::SAVE_AS,
        Act::SaveAs,
    );
}

pub fn open(pass: &mut Pass<'_>, path: &str) {
    pass.edits.push(Edit::Open {
        path: path.to_owned(),
        discard: false,
    });
}

fn edit(ui: &mut Ui, pass: &mut Pass<'_>) {
    for (name, icon, label, act) in [
        ("undo", Icon::Undo, label::UNDO, Act::Undo),
        ("redo", Icon::Redo, label::REDO, Act::Redo),
        ("rename", Icon::Rename, label::RENAME, Act::Rename),
        (
            "duplicate",
            Icon::Duplicate,
            label::DUPLICATE,
            Act::Duplicate,
        ),
        ("delete", Icon::Delete, label::DELETE, Act::Delete),
    ] {
        if act == Act::Rename {
            ui.separator();
        }
        act_item(ui, pass, &format!("menubar/edit/{name}"), icon, label, act);
    }
}

fn create(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    let flat = pass.editor.is_flat();
    for template in pass.editor.templates() {
        if matches!(
            template,
            Template::PointLight | Template::Camera | Template::Camera2d
        ) && !flat
        {
            ui.separator();
        }
        let (icon, color) = icons::of_template(template);
        let item = Item {
            icon: Some((icon, color)),
            enabled: !is_taken(pass.editor, template),
            ..Item::new(icon, texts::template(template).get(language))
        };
        let mark = format!("menubar/create/{}", template.name());
        let help = texts::template_help(template).get(language);
        let response = item.show(ui, pass, &mark).on_hover_text(help);
        if response.on_disabled_hover_text(help).clicked() {
            super::dialogs::create_now(pass, template);
        }
    }
    ui.separator();
    let has_file = pass.editor.document().path().is_some();
    let images = assets.of(AssetKind::Image);
    let why = if has_file {
        note::NO_IMAGES
    } else {
        note::IMAGE_NEEDS_FILE
    };
    let item = (icons::IMAGE, label::SPRITE, has_file);
    place_menu(ui, pass, "menubar/create/sprite", item, why, &images);
    if !flat {
        let models = assets.of(AssetKind::Model);
        let why = if has_file {
            note::NOTHING_TO_CHOOSE
        } else {
            note::MODEL_NEEDS_FILE
        };
        let item = (icons::MODEL, label::MODEL, has_file);
        place_menu(ui, pass, "menubar/create/model", item, why, &models);
    }
    ui.separator();
    act_item(
        ui,
        pass,
        "menubar/create/more",
        Icon::Plus,
        label::CREATE_MORE,
        Act::Create,
    );
}

/// A line that lists files of the project, to place one of them in the scene.
fn place_menu(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    ((icon, color), label, has_file): ((Icon, Color32), Text, bool),
    why: Text,
    files: &[&Asset],
) {
    let language = pass.language;
    let item = Item {
        icon: Some((icon, color)),
        enabled: !files.is_empty() && has_file,
        ..Item::new(icon, label.get(language))
    };
    let response = submenu(ui, pass, mark, item, |ui, pass| {
        ui.set_width(340.0);
        egui::ScrollArea::vertical()
            .max_height(420.0)
            .show(ui, |ui| {
                for file in files {
                    let item = Item {
                        icon: Some((icon, color)),
                        ..Item::new(icon, &file.path)
                    };
                    let line = format!("{mark}/{}", file.path);
                    if item.show(ui, pass, &line).clicked() {
                        pass.place = Some(file.path.clone());
                    }
                }
            });
    });
    response.on_disabled_hover_text(why.get(language));
}

/// Whether there is one already, of what there can only be one.
fn is_taken(editor: &Editor, template: Template) -> bool {
    let kind = match template {
        Template::Camera => ComponentKind::Camera,
        Template::Sun => ComponentKind::Sun,
        Template::Sky => ComponentKind::Sky,
        Template::Camera2d => ComponentKind::Camera2d,
        Template::Walker2d => ComponentKind::Walker2d,
        _ => return false,
    };
    let entities = editor.document().entities();
    entities
        .iter()
        .any(|record| record.component(kind).is_some())
}

fn view(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    act_item(
        ui,
        pass,
        "menubar/view/frame",
        Icon::Frame,
        label::FRAME,
        Act::Frame,
    );
    ui.separator();
    let options = &mut pass.editor.options;
    let (snapping, grid, colliders) = (options.snapping, options.grid, options.colliders);
    if choice(ui, pass, "menubar/view/grid", label::GRID, grid) {
        pass.editor.options.grid = !grid;
    }
    if choice(ui, pass, "menubar/view/snap", label::SNAP, snapping) {
        pass.editor.options.snapping = !snapping;
    }
    let item = Item {
        icon: None,
        ..Item::new(Icon::Colliders, label::COLLIDERS.get(language))
    };
    submenu(ui, pass, "menubar/view/colliders", item, |ui, pass| {
        collider_choices(ui, pass, "menubar/view/colliders", colliders);
    });
    if !pass.editor.is_flat() {
        ray_light(ui, pass);
        resolutions(ui, pass);
    }
    ui.separator();
    for (name, label, tab) in [
        ("hierarchy", label::HIERARCHY, None),
        ("inspector", label::INSPECTOR, None),
        ("files", label::ASSETS, Some(Tab::Files)),
        ("library", label::LIBRARY, Some(Tab::Library)),
        ("notices", label::NOTICES, Some(Tab::Notices)),
    ] {
        let shown = &pass.shown;
        let on = match tab {
            None if name == "hierarchy" => shown.hierarchy,
            None => shown.inspector,
            Some(tab) => shown.bottom && shown.tab == tab,
        };
        if choice(ui, pass, &format!("menubar/view/{name}"), label, on) {
            match tab {
                None if name == "hierarchy" => pass.shown.hierarchy = !on,
                None => pass.shown.inspector = !on,
                Some(tab) => {
                    pass.shown.bottom = !on;
                    pass.shown.tab = tab;
                }
            }
        }
    }
    ui.separator();
    let label = label::INTERFACE_SIZE.get(language);
    let item = Item::new(Icon::InterfaceSize, label);
    submenu(ui, pass, "menubar/view/scale", item, |ui, pass| {
        let now = pass.shown.scale().min(pass.shown.most);
        for scale in SCALES {
            let label = format!("{scale}%");
            let item = Item {
                enabled: scale <= pass.shown.most,
                ..Item::choice(&label, scale == now)
            };
            let response = item.show(ui, pass, &format!("menubar/view/scale/{scale}"));
            let help = note::SCALE_HELP.get(language);
            let response = response.on_hover_text(help).on_disabled_hover_text(help);
            if response.clicked() {
                pass.shown.scale = (scale != 100).then_some(scale);
            }
        }
    });
    // In both, for who chose the wrong one.
    let item = Item::new(Icon::Language, note::LANGUAGE_HELP.get(language));
    submenu(ui, pass, "toolbar/language", item, |ui, pass| {
        for choice in Language::ALL {
            let item = Item::choice(choice.name(), choice == language);
            let mark = format!("toolbar/language/{}", choice.code());
            if item.show(ui, pass, &mark).clicked() {
                pass.editor.language = choice;
                // This frame still has the last one.
                ui.ctx().request_repaint();
            }
        }
    });
}

/// Off and out of reach where there are no rays: what was chosen elsewhere stays
/// chosen, and the picture has the baked light.
fn ray_light(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let missing = pass.editor.no_ray_tracing();
    let help = match missing {
        Some(reason) => texts::no_ray_light(language, reason),
        None => note::RAY_LIGHT_HELP.get(language).to_owned(),
    };
    let enabled = missing.is_none();
    let traced = enabled && pass.editor.options.lighting == Lighting::Traced;
    let item = Item {
        enabled,
        ..Item::choice(label::RAY_LIGHT.get(language), traced)
    };
    let response = item.show(ui, pass, "menubar/view/lighting");
    let response = response.on_hover_text(&help).on_disabled_hover_text(&help);
    if response.clicked() {
        pass.editor.options.lighting = if traced {
            Lighting::Baked
        } else {
            Lighting::Traced
        };
    }
}

/// How many pixels the scene is drawn with before it gets to its size.
fn resolutions(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let item = Item {
        icon: None,
        ..Item::new(Icon::InterfaceSize, label::RESOLUTION.get(language))
    };
    submenu(ui, pass, "menubar/view/resolution", item, |ui, pass| {
        let now = pass.editor.options.resolution;
        for resolution in Resolution::ALL {
            let label = texts::resolution(resolution).get(language);
            let label = format!("{label} ({}%)", resolution.percent());
            let item = Item::choice(&label, resolution == now);
            let mark = format!("menubar/view/resolution/{}", resolution.name());
            let response = item.show(ui, pass, &mark);
            let response = response.on_hover_text(note::RESOLUTION_HELP.get(language));
            if response.clicked() {
                pass.editor.options.resolution = resolution;
            }
        }
        dlss(ui, pass);
    });
}

/// Off and out of reach where there is none, as the light of the rays.
fn dlss(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let missing = pass.editor.no_dlss();
    let help = match missing {
        Some(reason) => texts::no_dlss(language, reason),
        None => note::DLSS_HELP.get(language).to_owned(),
    };
    let enabled = missing.is_none();
    let is_on = enabled && pass.editor.options.upscaler == Upscaler::Dlss;
    ui.separator();
    let item = Item {
        enabled,
        ..Item::choice(label::DLSS.get(language), is_on)
    };
    let response = item.show(ui, pass, "menubar/view/resolution/dlss");
    let response = response.on_hover_text(&help).on_disabled_hover_text(&help);
    if response.clicked() {
        pass.editor.options.upscaler = if is_on { Upscaler::Own } else { Upscaler::Dlss };
    }
}

fn choice(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, label: Text, on: bool) -> bool {
    let item = Item::choice(label.get(pass.language), on);
    item.show(ui, pass, mark).clicked()
}

/// The lines with what physics makes of the scene, as in a menu.
pub fn collider_choices(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, now: Colliders) {
    for (name, choice) in [
        ("none", Colliders::None),
        ("selection", Colliders::Selection),
        ("all", Colliders::All),
    ] {
        let label = texts::colliders(choice).get(pass.language);
        let item = Item::choice(label, choice == now);
        if item.show(ui, pass, &format!("{mark}/{name}")).clicked() {
            pass.editor.options.colliders = choice;
        }
    }
}

/// In the middle of the window, or as close to it as there is room.
fn scene_name(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let unsaved = pass.editor.has_unsaved();
    let path = pass.editor.document().path();
    let (name, whole) = match path {
        Some(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (name.into_owned(), path.display().to_string())
        }
        None => (
            label::NO_FILE.get(language).to_owned(),
            note::NO_PATH.get(language).to_owned(),
        ),
    };
    let room = ui
        .available_rect_before_wrap()
        .shrink2(vec2(theme::S2, 0.0));
    if room.width() < 48.0 {
        return;
    }
    let painter = ui.painter();
    let font = theme::strong(theme::BODY);
    let wide = |text: &str| {
        let galley =
            painter.layout_no_wrap(text.to_owned(), theme::strong(theme::BODY), theme::TEXT);
        galley.size().x + 2.0
    };
    // In a small window there is only the dot.
    let state = label::UNSAVED.get(language);
    let told = unsaved && room.width() >= wide(&name) + wide(state) + 50.0;
    let mark = match (unsaved, told) {
        (true, true) => wide(state) + 22.0,
        (true, false) => 14.0,
        _ => 0.0,
    };
    let text = wide(&name).min(room.width() - mark - 24.0);
    let whole_width = 24.0 + text + mark;
    let middle = ui.ctx().content_rect().center().x - whole_width / 2.0;
    let left = middle.clamp(room.left(), (room.right() - whole_width).max(room.left()));
    let at =
        |from: f32, to: f32| Rect::from_min_max(pos2(from, room.top()), pos2(to, room.bottom()));
    let (sign, color) = icons::SCENE;
    icons::paint(
        painter,
        sign,
        pos2(left + 8.0, room.center().y),
        16.0,
        color,
    );
    let place = at(left + 24.0, left + 24.0 + text);
    widgets::line(ui, place, &name, font, theme::BRIGHT);
    let response = ui.interact(place, super::salted(&["scene name"]), Sense::hover());
    pass.mark(ui, "toolbar/scene", &response.on_hover_text(whole));
    if unsaved {
        let dot = pos2(place.right() + 9.0, room.center().y);
        ui.painter().circle_filled(dot, 3.5, theme::WARNING);
    }
    if told {
        let place = at(place.right() + 18.0, left + whole_width);
        let font = theme::font(theme::SMALL);
        widgets::line(ui, place, state, font, theme::WARNING);
        pass.mark_rect(ui, "toolbar/unsaved", place, true);
    }
}

/// Which panels there are.
fn panels(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let shown = &pass.shown;
    for (name, icon, label, on) in [
        (
            "inspector",
            Icon::PanelRight,
            label::INSPECTOR,
            shown.inspector,
        ),
        ("bottom", Icon::PanelBottom, label::ASSETS, shown.bottom),
        (
            "hierarchy",
            Icon::PanelLeft,
            label::HIERARCHY,
            shown.hierarchy,
        ),
    ] {
        let tip = texts::show_panel(language, label.get(language), on);
        let response = widgets::quiet_button(ui, icon, &tip, on);
        pass.mark(ui, &format!("toolbar/panel/{name}"), &response);
        if response.clicked() {
            match name {
                "inspector" => pass.shown.inspector = !on,
                "bottom" => pass.shown.bottom = !on,
                _ => pass.shown.hierarchy = !on,
            }
        }
    }
}

fn play(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    if pass.editor.is_playing() {
        let label = label::STOP.get(language);
        let response = widgets::wide_button(ui, Some(Icon::Stop), label, true, false, None);
        pass.mark(ui, "toolbar/stop", &response);
        if response
            .on_hover_text(note::PLAYING.get(language))
            .clicked()
        {
            pass.edits.push(Edit::StopPlay);
        }
        return;
    }
    let label = label::PLAY.get(language);
    let response = widgets::wide_button(ui, Some(Icon::Play), label, true, true, None);
    pass.mark(ui, "toolbar/play", &response);
    if response.on_hover_text(Act::Play.tip(language)).clicked() {
        pass.acts.push(Act::Play);
    }
}

fn bake(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let used = pass.light != LightStatus::NotUsed;
    let enabled = used && !pass.editor.is_baking();
    let tip = if used {
        let label = bake_label(pass);
        format!("{label}\n{}", texts::light(pass.light).get(language))
    } else {
        note::NOTHING_TO_BAKE.get(language).to_owned()
    };
    let old = matches!(pass.light, LightStatus::Outdated | LightStatus::Missing);
    // Words, when there is something to do.
    let told = (old || pass.editor.is_baking()) && has_words(ui);
    let response = if told {
        let label = bake_label(pass);
        widgets::wide_button(ui, Some(Icon::Bake), label, enabled, false, None)
            .on_hover_text(&tip)
            .on_disabled_hover_text(&tip)
    } else {
        widgets::icon_button(ui, Icon::Bake, &tip, enabled, false)
    };
    pass.mark(ui, "toolbar/bake", &response);
    if old && enabled {
        let at = response.rect.right_top() + vec2(-6.0, 6.0);
        ui.painter().circle_filled(at, 3.5, theme::WARNING);
    }
    if response.clicked() {
        pass.edits.push(Edit::Bake);
    }
}

/// The button for the light has room for its words.
pub fn has_words(ui: &Ui) -> bool {
    ui.ctx().content_rect().width() >= 1100.0
}

/// What making the light again would do now.
pub fn bake_label(pass: &Pass<'_>) -> &'static str {
    let label = if pass.editor.is_baking() {
        label::BAKING
    } else if pass.editor.has_unsaved() || pass.no_file {
        label::SAVE_AND_BAKE
    } else {
        label::BAKE
    };
    label.get(pass.language)
}

/// A line between groups.
pub fn gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, theme::ROW), Sense::hover());
    let line = rect.shrink2(vec2(0.0, 6.0));
    let stroke = egui::Stroke::new(1.0, theme::EDGE);
    ui.painter().vline(rect.center().x, line.y_range(), stroke);
}

/// A sign for an act, off when the act would do nothing.
pub fn icon(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, icon: Icon, act: Act) {
    let enabled = act.applies(pass);
    let response = widgets::icon_button(ui, icon, &act.tip(pass.language), enabled, false);
    pass.mark(ui, mark, &response);
    if response.clicked() {
        pass.acts.push(act);
    }
}

pub fn button(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    mark: &str,
    label: &str,
    enabled: bool,
    tip: &str,
) -> bool {
    let response = widgets::wide_button(ui, None, label, enabled, false, None)
        .on_hover_text(tip)
        .on_disabled_hover_text(tip);
    pass.mark(ui, mark, &response);
    response.clicked()
}

/// The strip at the bottom: what the mouse does, what is selected and how the
/// scene is.
pub fn status(ui: &mut Ui, pass: &mut Pass<'_>, hint: &[(Icon, Text)]) {
    let language = pass.language;
    let frame = egui::Frame::new()
        .fill(theme::BACK)
        .inner_margin(Margin::symmetric(10, 2));
    let bar = egui::Panel::bottom("status")
        .exact_size(26.0)
        .frame(frame)
        .show_separator_line(false);
    bar.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            notices(ui, pass);
            told(ui, Icon::Snap, &snap(pass), "status/snap", pass);
            if pass.light != LightStatus::NotUsed {
                light(ui, pass);
            }
            let count = pass.editor.document().entities().len();
            let text = texts::entities(language, count);
            told(ui, Icon::Scene, &text, "status/scene", pass);
            if let Some(id) = pass.editor.selection().map(str::to_owned) {
                let record = pass.editor.document().entity(&id);
                if let Some(record) = record.cloned() {
                    let ((icon, _), _) = icons::of_entity(&record);
                    told(ui, icon, &record.name, "status/selection", pass);
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                for (index, (icon, text)) in hint.iter().enumerate() {
                    let text = theme::small(text.get(language));
                    let galley = egui::WidgetText::from(text.clone()).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Small,
                    );
                    let fits = galley.size().x + 26.0 <= ui.available_width();
                    // The first one is worth reading in part.
                    if !fits && (index > 0 || ui.available_width() < 90.0) {
                        break;
                    }
                    icons::show(ui, *icon, 16.0, theme::WEAK);
                    ui.add(egui::Label::new(text).truncate());
                    ui.add_space(theme::S3);
                }
            });
        });
    });
}

fn told(ui: &mut Ui, icon: Icon, text: &str, mark: &str, pass: &mut Pass<'_>) -> Response {
    let text = if text.chars().count() > 28 {
        let start: String = text.chars().take(26).collect();
        format!("{}…", start.trim_end())
    } else {
        text.to_owned()
    };
    let response = ui.label(theme::small(text));
    icons::show(ui, icon, 16.0, theme::FAINT);
    ui.add_space(theme::S2);
    pass.mark(ui, mark, &response);
    response
}

fn snap(pass: &Pass<'_>) -> String {
    let options = &pass.editor.options;
    if options.snapping {
        texts::steps(pass.language, options.snap)
    } else {
        label::FREE.get(pass.language).to_owned()
    }
}

/// How the baked light is, in a few words.
pub fn light_text(pass: &Pass<'_>) -> (Text, Color32) {
    match pass.light {
        _ if pass.editor.is_baking() => (label::BAKING, theme::ACCENT),
        LightStatus::Outdated => (note::LIGHT_OLD, theme::WARNING),
        LightStatus::Missing => (note::LIGHT_MISSING, theme::WARNING),
        LightStatus::Current => (note::LIGHT_CURRENT, theme::WEAK),
        LightStatus::NotUsed | LightStatus::Unknown => (texts::light(pass.light), theme::WEAK),
    }
}

fn light(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let (text, color) = light_text(pass);
    let text = RichText::new(text.get(language))
        .size(theme::SMALL)
        .color(color);
    let response = ui.label(text);
    pass.mark(ui, "status/light", &response);
    response.on_hover_text(texts::light(pass.light).get(language));
    icons::show(ui, Icon::Bake, 16.0, color);
    ui.add_space(theme::S2);
}

/// How many there are, the worst first. A click shows them.
fn notices(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let (count, worst) = super::notices::worst(pass.editor);
    let (icon, color) = worst.map_or((Icon::Good, theme::WEAK), super::notices::sign);
    let text = texts::notices(language, count);
    let font = theme::font(theme::SMALL);
    let galley = ui.painter().layout_no_wrap(
        text,
        font,
        if count > 0 { theme::TEXT } else { theme::WEAK },
    );
    let size = vec2(galley.size().x + 34.0, 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    pass.mark(ui, "status/notices", &response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme::BUTTON);
    }
    let middle = rect.center().y;
    icons::paint(
        ui.painter(),
        icon,
        pos2(rect.left() + 14.0, middle),
        16.0,
        color,
    );
    let at = Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + 26.0, middle), galley.size());
    ui.painter().galley(at.min, galley, theme::TEXT);
    let response = response.on_hover_text(label::NOTICES.get(language));
    if response.clicked() {
        pass.shown.bottom = !(pass.shown.bottom && pass.shown.tab == Tab::Notices);
        pass.shown.tab = Tab::Notices;
    }
}

/// A menu that opens from a small button. Its lines are as wide as `width`.
pub fn popup(response: &Response, width: f32, contents: impl FnOnce(&mut Ui)) {
    Popup::menu(response).show(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 1.0;
        contents(ui);
    });
}
