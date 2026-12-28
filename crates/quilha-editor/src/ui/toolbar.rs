//! The strip at the top: files, history, light and play.

use egui::{Align, Button, Layout, Margin, RichText, Ui};
use quilha_engine::scene::LightStatus;

use super::{Act, Pass, theme};
use crate::pt;
use crate::state::Edit;

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>) {
    let frame = egui::Frame::new()
        .fill(theme::RAISED)
        .inner_margin(Margin::symmetric(12, 8));
    egui::Panel::top("toolbar").frame(frame).show(ui, |ui| {
        ui.horizontal(|ui| {
            act(ui, pass, "toolbar/new", pt::label::NEW, Act::New);
            act(ui, pass, "toolbar/open", pt::label::OPEN, Act::Open);
            act(ui, pass, "toolbar/save", pt::label::SAVE, Act::Save);
            act(ui, pass, "toolbar/save-as", pt::label::SAVE_AS, Act::SaveAs);
            gap(ui);
            act(ui, pass, "toolbar/undo", pt::label::UNDO, Act::Undo);
            act(ui, pass, "toolbar/redo", pt::label::REDO, Act::Redo);
            gap(ui);
            // What is at the right takes its place first, and the name the rest.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                act(
                    ui,
                    pass,
                    "toolbar/shortcuts",
                    pt::label::SHORTCUTS,
                    Act::Shortcuts,
                );
                play(ui, pass);
                bake(ui, pass);
                ui.add_space(12.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    scene_name(ui, pass);
                });
            });
        });
    });
}

fn scene_name(ui: &mut Ui, pass: &mut Pass<'_>) {
    let unsaved = pass.editor.has_unsaved();
    let path = pass.editor.document().path();
    let (name, whole) = match path {
        Some(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            (name.into_owned(), path.display().to_string())
        }
        None => (pt::label::NO_FILE.to_owned(), pt::text::NO_PATH.to_owned()),
    };
    if unsaved {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 4.0, theme::WARNING);
    }
    let text = RichText::new(name).color(theme::BRIGHT);
    let mark = if unsaved { 90.0 } else { 0.0 };
    let width = (ui.available_width() - mark).max(40.0);
    let response = ui.scope(|ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(text).truncate())
    });
    let response = response.inner.on_hover_text(whole);
    pass.mark(ui, "toolbar/scene", &response);
    if unsaved {
        ui.label(RichText::new(pt::label::UNSAVED).color(theme::WARNING));
    }
}

fn play(ui: &mut Ui, pass: &mut Pass<'_>) {
    if pass.editor.is_playing() {
        if button(
            ui,
            pass,
            "toolbar/stop",
            pt::label::STOP,
            true,
            pt::text::PLAYING,
        ) {
            pass.edits.push(Edit::StopPlay);
        }
    } else {
        act(ui, pass, "toolbar/play", pt::label::PLAY, Act::Play);
    }
}

fn bake(ui: &mut Ui, pass: &mut Pass<'_>) {
    let (label, enabled) = if pass.editor.is_baking() {
        (pt::label::BAKING, false)
    } else if pass.editor.has_unsaved() || pass.no_file {
        (pt::label::SAVE_AND_BAKE, true)
    } else {
        (pt::label::BAKE, true)
    };
    let used = pass.light != LightStatus::NotUsed;
    let tip = if used {
        pt::light(pass.light)
    } else {
        pt::text::NOTHING_TO_BAKE
    };
    if button(ui, pass, "toolbar/bake", label, enabled && used, tip) {
        pass.edits.push(Edit::Bake);
    }
}

/// A line between groups.
pub fn gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, theme::ROW), egui::Sense::hover());
    let line = rect.shrink2(egui::vec2(0.0, 4.0));
    let stroke = egui::Stroke::new(1.0, theme::PRESSED);
    ui.painter().vline(rect.center().x, line.y_range(), stroke);
}

/// A button of an act, off when the act would do nothing.
pub fn act(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, label: &str, act: Act) {
    let enabled = act.applies(pass);
    if button(ui, pass, mark, label, enabled, &act.tip()) {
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
    let response = ui
        .add_enabled(enabled, Button::new(label))
        .on_hover_text(tip)
        .on_disabled_hover_text(tip);
    pass.mark(ui, mark, &response);
    response.clicked()
}
