//! What there is to do while no scene is open.

use egui::{Align, Layout, Margin, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use quilha_engine::{Asset, AssetKind};

use super::assets::{Assets, thumbnail};
use super::icons::{self, Icon};
use super::{Act, Pass, dialogs, salted, theme, toolbar, widgets};
use crate::texts::{self, label, note};

/// Of all of it.
const WIDTH: f32 = 920.0;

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
            let whole = ui.available_width();
            let width = WIDTH.min(whole - 2.0 * theme::S5);
            let side = ((whole - width) / 2.0).floor();
            let top = ((ui.available_height() - 640.0) / 3.0).clamp(theme::S5, 120.0);
            let left = ui.min_rect().left() + side;
            let area = Rect::from_min_size(
                pos2(left, ui.min_rect().top() + top),
                vec2(width, f32::INFINITY),
            );
            let builder = egui::UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Min));
            let used = ui.scope_builder(builder, |ui| contents(ui, pass, assets));
            let below = used.response.rect.bottom() + theme::S5 - ui.min_rect().bottom();
            ui.add_space(below.max(0.0));
        });
    });
}

fn contents(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        icons::logo(ui.painter(), rect.center(), 52.0);
        ui.add_space(theme::S2);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            let title = egui::RichText::new("Quilha").font(theme::strong(theme::HUGE));
            ui.label(title.color(theme::BRIGHT));
            ui.label(theme::small(note::WELCOME.get(language)));
        });
    });
    ui.add_space(theme::S4);
    ui.horizontal(|ui| {
        for (name, icon, label, act, main) in [
            ("new", Icon::New, label::NEW_ITEM, Act::New, true),
            ("open", Icon::Open, label::OPEN_ITEM, Act::Open, false),
        ] {
            let label = label.get(language);
            let button = widgets::wide_button(ui, Some(icon), label, true, main, Some(150.0));
            pass.mark(ui, &format!("start/{name}"), &button);
            if button.on_hover_text(act.tip(language)).clicked() {
                pass.acts.push(act);
            }
        }
        let label = label::EMPTY_START.get(language);
        let empty = widgets::wide_button(ui, Some(Icon::Scene), label, true, false, Some(150.0));
        pass.mark(ui, "start/empty", &empty);
        let help = note::EMPTY_START_HELP.get(language);
        if empty.on_hover_text(help).clicked() {
            pass.shown.start = false;
        }
    });
    ui.add_space(theme::S5);

    let recent = pass.recent;
    if !recent.is_empty() {
        ui.label(theme::title(label::RECENT.get(language)));
        ui.add_space(theme::S1);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (index, path) in recent.iter().take(4).enumerate() {
                let line = dialogs::scene_line(ui, path, "", false);
                pass.mark(ui, &format!("start/recent/{index}"), &line);
                if line.clicked() {
                    toolbar::open(pass, path);
                }
            }
        });
        ui.add_space(theme::S4);
    }

    ui.label(theme::title(label::PROJECT_SCENES.get(language)));
    ui.add_space(theme::S1);
    let scenes = assets.of(AssetKind::Scene);
    if scenes.is_empty() {
        ui.label(theme::small(note::NO_SCENES.get(language)));
    }
    tiles(ui, pass, &scenes);
    ui.add_space(theme::S4);
    ui.label(theme::title(label::TIPS.get(language)));
    ui.add_space(theme::S1);
    for (icon, tip) in texts::TIPS {
        ui.horizontal(|ui| {
            icons::show(ui, icon, 16.0, theme::ACCENT);
            ui.add(egui::Label::new(theme::small(tip.get(language))).wrap());
        });
    }
}

fn tiles(ui: &mut Ui, pass: &mut Pass<'_>, scenes: &[&Asset]) {
    const GAP: f32 = 10.0;
    let whole = ui.available_width();
    let columns = ((whole + GAP) / (200.0 + GAP)).floor().max(1.0);
    let width = ((whole + GAP) / columns - GAP).floor();
    let height = (width * 0.56).round() + 46.0;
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
                    pos2(rect.right() - 5.0, rect.bottom() - 43.0),
                );
                thumbnail(ui, pass, scene, picture, icons::SCENE);
                let (folder, name) = scene.path.rsplit_once('/').unwrap_or(("", &scene.path));
                let line = |top: f32| {
                    let from = pos2(rect.left() + 10.0, rect.bottom() - top);
                    Rect::from_min_size(from, vec2(width - 20.0, 17.0))
                };
                let (body, small) = (theme::font(theme::BODY), theme::font(theme::SMALL));
                widgets::line(ui, line(39.0), name, body, theme::BRIGHT);
                widgets::line(ui, line(22.0), folder, small, theme::WEAK);
            }
        });
        ui.add_space(4.0);
    }
}
