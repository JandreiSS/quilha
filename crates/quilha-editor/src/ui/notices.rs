//! What the editor has to tell: the list at the bottom and the conflict strip.

use egui::{Align, Color32, Layout, Margin, RichText, ScrollArea, Ui, vec2};

use super::{Act, Pass, name_of, theme, toolbar, widgets};
use crate::state::{Edit, Level, Notice};
use crate::texts::{label, note};

/// Asks what to do with a file that someone else changed.
pub fn conflict(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    if !pass.editor.conflict() {
        return;
    }
    let frame = egui::Frame::new()
        .fill(Color32::from_rgb(0x4a, 0x3a, 0x17))
        .inner_margin(Margin::symmetric(12, 8));
    egui::Panel::top("conflict").frame(frame).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            let text = if pass.editor.has_unsaved() {
                note::CONFLICT.get(language)
            } else {
                note::CONFLICT_REDO.get(language)
            };
            let text = RichText::new(text).color(theme::BRIGHT);
            ui.label(text);
            ui.add_space(8.0);
            let mut choice = |ui: &mut Ui, name: &str, label: &str| {
                toolbar::button(ui, pass, &format!("conflict/{name}"), label, true, label)
            };
            let reload = choice(ui, "reload", label::RELOAD_AND_LOSE.get(language));
            let keep = choice(ui, "keep-mine", label::KEEP_MINE.get(language));
            let save_as = choice(ui, "save-as", label::SAVE_AS.get(language));
            if reload {
                pass.edits.push(Edit::Reload { discard: true });
            }
            if keep {
                pass.edits.push(Edit::KeepMine);
            }
            if save_as {
                pass.acts.push(Act::SaveAs);
            }
        });
    });
}

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    // The newest is the one to read.
    let notices: Vec<Notice> = pass.editor.notices().iter().rev().cloned().collect();
    let models = pass.editor.model_problems();
    ui.horizontal(|ui| {
        ui.label(theme::title(label::NOTICES.get(language)));
        let count = notices.len() + models.len();
        if count > 0 {
            ui.label(RichText::new(count.to_string()).color(theme::WEAK));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Even when there is nothing to clear, so that the list stays put.
            let some = !notices.is_empty();
            let tip = label::CLEAR.get(language);
            if toolbar::button(ui, pass, "notices/clear", tip, some, tip) {
                let all = notices.iter().map(|notice| Edit::Dismiss(notice.id));
                pass.edits.extend(all);
            }
        });
    });
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if notices.is_empty() && models.is_empty() {
            ui.weak(note::NO_NOTICES.get(language));
        }
        for (index, text) in models.iter().enumerate() {
            card(ui, Level::Error, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let label = label::TRY_AGAIN.get(language);
                    let mark = format!("notices/model/{index}/retry");
                    if toolbar::button(ui, pass, &mark, label, true, label) {
                        pass.edits.push(Edit::RetryModels);
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add(egui::Label::new(text).wrap().selectable(true));
                    });
                });
            });
        }
        for notice in &notices {
            card(ui, notice.level, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let close = widgets::cross(ui).on_hover_text(label::CLOSE.get(language));
                    pass.mark(ui, &format!("notices/{}/close", notice.id), &close);
                    if close.clicked() {
                        pass.edits.push(Edit::Dismiss(notice.id));
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.add(
                            egui::Label::new(notice.text.get(language))
                                .wrap()
                                .selectable(true),
                        );
                        entity(ui, pass, notice);
                    });
                });
            });
        }
    });
}

/// What a notice is about, to go there.
fn entity(ui: &mut Ui, pass: &mut Pass<'_>, notice: &Notice) {
    let language = pass.language;
    let Some(entity) = &notice.entity else {
        return;
    };
    if pass.editor.document().entity(entity).is_none() {
        return;
    }
    let label = format!(
        "{} {}",
        label::SELECT.get(language),
        name_of(pass.editor, entity)
    );
    let link = ui.link(label);
    pass.mark(ui, &format!("notices/{}/entity", notice.id), &link);
    if link.clicked() {
        pass.edits.push(Edit::Select(Some(entity.clone())));
    }
}

/// A box with the color of the level at its left.
fn card(ui: &mut Ui, level: Level, contents: impl FnOnce(&mut Ui)) {
    let color = match level {
        Level::Info => theme::ACCENT,
        Level::Warning => theme::WARNING,
        Level::Error => theme::ERROR,
    };
    let frame = egui::Frame::new()
        .fill(theme::RAISED)
        .corner_radius(theme::RADIUS)
        .inner_margin(Margin {
            left: 14,
            right: 8,
            top: 7,
            bottom: 7,
        });
    let response = frame.show(ui, |ui| {
        // A layout from the right takes all the height it is given.
        let width = ui.available_width();
        ui.allocate_ui(vec2(width, 0.0), contents);
        ui.set_min_width(width);
    });
    let rect = response.response.rect;
    let strip = egui::Rect::from_min_size(rect.min, vec2(4.0, rect.height()));
    ui.painter().rect_filled(strip, theme::RADIUS, color);
}
