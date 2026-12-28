//! The strip at the top: files, history, light and play.

use egui::{Align, Button, Layout, Margin, RichText, Ui};
use quilha_engine::scene::LightStatus;

use super::{Act, Pass, theme};
use crate::state::Edit;
use crate::texts::{self, Text, label, note};

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>) {
    let frame = egui::Frame::new()
        .fill(theme::RAISED)
        .inner_margin(Margin::symmetric(12, 8));
    egui::Panel::top("toolbar").frame(frame).show(ui, |ui| {
        ui.horizontal(|ui| {
            act(ui, pass, "toolbar/new", label::NEW, Act::New);
            act(ui, pass, "toolbar/open", label::OPEN, Act::Open);
            act(ui, pass, "toolbar/save", label::SAVE, Act::Save);
            act(ui, pass, "toolbar/save-as", label::SAVE_AS, Act::SaveAs);
            gap(ui);
            act(ui, pass, "toolbar/undo", label::UNDO, Act::Undo);
            act(ui, pass, "toolbar/redo", label::REDO, Act::Redo);
            gap(ui);
            // What is at the right takes its place first, and the name the rest.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                super::language::show(ui, pass);
                act(
                    ui,
                    pass,
                    "toolbar/shortcuts",
                    label::SHORTCUTS,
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
    if unsaved {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 4.0, theme::WARNING);
    }
    let text = RichText::new(name).color(theme::BRIGHT);
    // In a small window there is only the dot.
    let told = unsaved && ui.available_width() >= 150.0;
    let mark = if told { 90.0 } else { 0.0 };
    let width = (ui.available_width() - mark).max(40.0);
    let response = ui.scope(|ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(text).truncate())
    });
    let response = response.inner.on_hover_text(whole);
    pass.mark(ui, "toolbar/scene", &response);
    if told {
        let text = RichText::new(label::UNSAVED.get(language)).color(theme::WARNING);
        let response = ui.label(text);
        pass.mark(ui, "toolbar/unsaved", &response);
    }
}

fn play(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    if pass.editor.is_playing() {
        if button(
            ui,
            pass,
            "toolbar/stop",
            label::STOP.get(language),
            true,
            note::PLAYING.get(language),
        ) {
            pass.edits.push(Edit::StopPlay);
        }
    } else {
        act(ui, pass, "toolbar/play", label::PLAY, Act::Play);
    }
}

fn bake(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    let (label, enabled) = if pass.editor.is_baking() {
        (label::BAKING.get(language), false)
    } else if pass.editor.has_unsaved() || pass.no_file {
        (label::SAVE_AND_BAKE.get(language), true)
    } else {
        (label::BAKE.get(language), true)
    };
    let used = pass.light != LightStatus::NotUsed;
    let tip = if used {
        texts::light(pass.light).get(language)
    } else {
        note::NOTHING_TO_BAKE.get(language)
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
pub fn act(ui: &mut Ui, pass: &mut Pass<'_>, mark: &str, label: Text, act: Act) {
    let language = pass.language;
    let enabled = act.applies(pass);
    if button(
        ui,
        pass,
        mark,
        label.get(language),
        enabled,
        &act.tip(language),
    ) {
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
