//! What there is to do while no scene is open.

use egui::{Align, Layout, Margin, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use quilha_engine::{Asset, AssetKind};

use super::assets::{Assets, thumbnail};
use super::icons::{self, Icon};
use super::{Act, Pass, dialogs, notices, salted, theme, toolbar, widgets};
use crate::texts::{self, label, note};

/// Of all of it: as much of the window as looks good, between these.
const WIDTH: [f32; 2] = [1160.0, 1720.0];
/// Of the column at the right, with the recent scenes and the tips.
const SIDE: f32 = 340.0;
const BUTTON: f32 = 156.0;

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(theme::LARGE_RADIUS)
        .outer_margin(Margin::same(theme::GAP * 2));
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0.0, theme::BACK);
    let page = egui::CentralPanel::no_frame().frame(frame);
    page.show(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let whole = ui.available_size();
            let width = (whole.x * 0.68)
                .clamp(WIDTH[0], WIDTH[1])
                .min(whole.x - 2.0 * theme::S5)
                .floor();
            let side = ((whole.x - width) / 2.0).floor();
            // Known from the last frame, to be a little above the middle.
            let known = salted(&["start", "height"]);
            let height = ui
                .data(|data| data.get_temp::<f32>(known))
                .unwrap_or(whole.y);
            let top = ((whole.y - height) * 0.42).max(theme::S5).floor();
            let area = Rect::from_min_size(
                ui.min_rect().min + vec2(side, top),
                vec2(width, f32::INFINITY),
            );
            let builder = egui::UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Min));
            let used = ui.scope_builder(builder, |ui| contents(ui, pass, assets));
            let used = used.response.rect;
            // Not to the last digit, which follows the place and never settles.
            if (used.height() - height).abs() > 1.0 {
                ui.data_mut(|data| data.insert_temp(known, used.height()));
                ui.ctx().request_repaint();
            }
            let below = used.bottom() + theme::S5 - ui.min_rect().bottom();
            ui.add_space(below.max(0.0));
        });
    });
}

fn contents(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        icons::logo(ui.painter(), rect.center(), 60.0);
        ui.add_space(theme::S2);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let title = egui::RichText::new("Quilha").font(theme::strong(theme::HUGE));
            ui.label(title.color(theme::BRIGHT));
            let welcome = egui::RichText::new(note::WELCOME.get(pass.language));
            ui.label(welcome.color(theme::WEAK));
        });
        if ui.available_width() > 4.0 * BUTTON + theme::S5 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                buttons(ui, pass, true);
            });
        }
    });
    ui.add_space(theme::S5);
    if notices::worst(pass.editor).0 > 0 {
        // There is no list of notices here to tell why a scene did not open.
        let cards = ui.scope(|ui| notices::cards(ui, pass)).response;
        // The scene that did not open may be far below.
        let known = salted(&["start", "notice"]);
        let newest = pass.editor.notices().last().map(|notice| notice.id);
        if newest.is_some() && ui.data(|data| data.get_temp(known)) != newest {
            ui.data_mut(|data| data.insert_temp(known, newest.unwrap_or_default()));
            cards.scroll_to_me_animation(Some(Align::Min), egui::style::ScrollAnimation::none());
        }
        ui.add_space(theme::S4);
    }
    let whole = ui.available_width();
    if whole < 3.0 * SIDE {
        if whole <= 4.0 * BUTTON + theme::S5 + 240.0 {
            ui.horizontal_wrapped(|ui| buttons(ui, pass, false));
            ui.add_space(theme::S4);
        }
        scenes(ui, pass, assets);
        ui.add_space(theme::S4);
        aside(ui, pass);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::S5;
        ui.vertical(|ui| {
            ui.set_width(whole - SIDE - theme::S5);
            scenes(ui, pass, assets);
        });
        ui.vertical(|ui| {
            ui.set_width(SIDE);
            aside(ui, pass);
        });
    });
}

/// `last_first` is for a layout from the right.
fn buttons(ui: &mut Ui, pass: &mut Pass<'_>, last_first: bool) {
    let language = pass.language;
    let mut order = ["new", "new-2d", "open", "empty"];
    if last_first {
        order.reverse();
    }
    for name in order {
        let (icon, label, tip) = match name {
            "new" => (Icon::New, label::NEW_ITEM, Act::New.tip(language)),
            "new-2d" => (Icon::New, label::NEW_FLAT_ITEM, Act::NewFlat.tip(language)),
            "open" => (Icon::Open, label::OPEN_ITEM, Act::Open.tip(language)),
            _ => {
                let help = note::EMPTY_START_HELP.get(language);
                (Icon::Scene, label::EMPTY_START, help.to_owned())
            }
        };
        let label = label.get(language);
        let main = name == "new";
        let button = widgets::wide_button(ui, Some(icon), label, true, main, Some(BUTTON));
        pass.mark(ui, &format!("start/{name}"), &button);
        if button.on_hover_text(tip).clicked() {
            match name {
                "new" => pass.acts.push(Act::New),
                "new-2d" => pass.acts.push(Act::NewFlat),
                "open" => pass.acts.push(Act::Open),
                _ => pass.shown.start = false,
            }
        }
    }
}

fn scenes(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    ui.label(theme::title(label::PROJECT_SCENES.get(language)));
    ui.add_space(theme::S1);
    let scenes = assets.of(AssetKind::Scene);
    if scenes.is_empty() {
        ui.label(theme::small(note::NO_SCENES.get(language)));
    }
    tiles(ui, pass, &scenes);
}

/// The recent scenes and what to know first.
fn aside(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let recent = pass.recent;
    if !recent.is_empty() {
        ui.label(theme::title(label::RECENT.get(language)));
        ui.add_space(theme::S1);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (index, path) in recent.iter().take(5).enumerate() {
                let line = dialogs::scene_line(ui, path, "", false);
                pass.mark(ui, &format!("start/recent/{index}"), &line);
                if line.clicked() {
                    toolbar::open(pass, path);
                }
            }
        });
        ui.add_space(theme::S4);
    }
    ui.label(theme::title(label::TIPS.get(language)));
    ui.add_space(theme::S1);
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = theme::S2;
        for (icon, tip) in texts::TIPS {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::S3;
                icons::show(ui, icon, 20.0, theme::ACCENT);
                let text = egui::RichText::new(tip.get(language)).color(theme::TEXT);
                ui.add(egui::Label::new(text).wrap());
            });
        }
    });
}

fn tiles(ui: &mut Ui, pass: &mut Pass<'_>, scenes: &[&Asset]) {
    const GAP: f32 = 10.0;
    let whole = ui.available_width();
    let least = (whole / 4.0 + GAP).clamp(200.0, 400.0);
    let columns = ((whole + GAP) / (least + GAP)).floor().max(1.0);
    let width = ((whole + GAP) / columns - GAP).floor();
    let height = (width * 0.56).round() + 50.0;
    for line in scenes.chunks(columns as usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for scene in line {
                let (_, rect) = ui.allocate_space(vec2(width, height));
                let id = salted(&["start", &scene.path]);
                let response = ui.interact(rect, id, Sense::click());
                pass.mark(ui, &format!("start/scene/{}", scene.path), &response);
                if response.clicked() {
                    toolbar::open(pass, &scene.path);
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let hot = response.hovered() || response.has_focus();
                let fill = if hot { theme::HOVERED } else { theme::RAISED };
                ui.painter().rect_filled(rect, theme::LARGE_RADIUS, fill);
                let picture = Rect::from_min_max(
                    rect.min + vec2(5.0, 5.0),
                    pos2(rect.right() - 5.0, rect.bottom() - 47.0),
                );
                thumbnail(ui, pass, scene, picture, icons::SCENE);
                let (folder, name) = scene.path.rsplit_once('/').unwrap_or(("", &scene.path));
                let line = |top: f32| {
                    let from = pos2(rect.left() + 10.0, rect.bottom() - top);
                    Rect::from_min_size(from, vec2(width - 20.0, 18.0))
                };
                let (body, small) = (theme::font(theme::BODY), theme::font(theme::SMALL));
                widgets::line(ui, line(43.0), name, body, theme::BRIGHT);
                widgets::folder(ui, line(24.0), folder, small, theme::WEAK);
            }
        });
        ui.add_space(4.0);
    }
}
