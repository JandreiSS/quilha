//! The menu with the languages of the interface.

use egui::{Popup, Ui};

use super::Pass;
use crate::texts::{Language, note};

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>) {
    let now = pass.language;
    let button = ui
        .button(now.code().to_uppercase())
        .on_hover_text(note::LANGUAGE_HELP.get(now));
    pass.mark(ui, "toolbar/language", &button);
    Popup::menu(&button).show(|ui| {
        for language in Language::ALL {
            let choice = ui.selectable_label(language == now, language.name());
            pass.mark(
                ui,
                &format!("toolbar/language/{}", language.code()),
                &choice,
            );
            if choice.clicked() {
                pass.editor.language = language;
                // This frame still has the last one.
                ui.ctx().request_repaint();
                ui.close();
            }
        }
    });
}
