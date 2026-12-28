//! What the editor has to tell: the list at the bottom and the conflict strip.

use egui::{Align, Color32, Layout, Margin, ScrollArea, Ui, vec2};

use super::icons::{self, Icon};
use super::{Act, Pass, hierarchy, name_of, theme, toolbar, widgets};
use crate::state::{Edit, Editor, Level, Notice};
use crate::texts::{self, label, note};

/// The sign and the color of each level.
pub fn sign(level: Level) -> (Icon, Color32) {
    match level {
        Level::Info => (Icon::Info, theme::ACCENT),
        Level::Warning => (Icon::Warning, theme::WARNING),
        Level::Error => (Icon::Error, theme::ERROR),
    }
}

/// How many there are, and the worst level of them.
pub fn worst(editor: &Editor) -> (usize, Option<Level>) {
    let models = editor.model_problems().len();
    let levels = || editor.notices().iter().map(|notice| notice.level);
    let has = |level| levels().any(|other| other == level);
    let worst = if models > 0 || has(Level::Error) {
        Some(Level::Error)
    } else if has(Level::Warning) {
        Some(Level::Warning)
    } else {
        levels().next()
    };
    (levels().count() + models, worst)
}

/// Asks what to do with a file that someone else changed.
pub fn conflict(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    if !pass.editor.conflict() {
        return;
    }
    let frame = egui::Frame::new()
        .fill(theme::WARNING_BACK)
        .corner_radius(theme::LARGE_RADIUS)
        .inner_margin(Margin::symmetric(12, 8))
        .outer_margin(Margin::same(theme::GAP));
    let strip = egui::Panel::top("conflict")
        .frame(frame)
        .show_separator_line(false);
    strip.show(ui, |ui| {
        ui.horizontal(|ui| {
            let text = if pass.editor.has_unsaved() {
                note::CONFLICT.get(language)
            } else {
                note::CONFLICT_REDO.get(language)
            };
            icons::show(ui, Icon::Warning, 20.0, theme::WARNING);
            let mut choice = |ui: &mut Ui, name: &str, label: &str| {
                toolbar::button(ui, pass, &format!("conflict/{name}"), label, true, label)
            };
            // The buttons take their place first, from the right, and the text the rest.
            let layout = Layout::right_to_left(Align::Center);
            let [reload, keep, save_as] = ui
                .with_layout(layout, |ui| {
                    let save_as = choice(ui, "save-as", label::SAVE_AS.get(language));
                    let keep = choice(ui, "keep-mine", label::KEEP_MINE.get(language));
                    let reload = choice(ui, "reload", label::RELOAD_AND_LOSE.get(language));
                    ui.add_space(theme::S2);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let text = egui::RichText::new(text).color(theme::BRIGHT);
                        ui.add(egui::Label::new(text).wrap());
                    });
                    [reload, keep, save_as]
                })
                .inner;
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

/// At the right of the tab, from the right.
pub fn bar(ui: &mut Ui, pass: &mut Pass<'_>) {
    let notices = pass.editor.notices().iter();
    let all: Vec<Edit> = notices.map(|notice| Edit::Dismiss(notice.id)).collect();
    let tip = label::CLEAR.get(pass.language);
    if toolbar::button(ui, pass, "notices/clear", tip, !all.is_empty(), tip) {
        pass.edits.extend(all);
    }
}

pub fn show(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if worst(pass.editor).0 == 0 {
            let text = note::NO_NOTICES_HELP.get(language);
            hierarchy::nothing(ui, Icon::Good, note::NO_NOTICES.get(language), text);
        }
        cards(ui, pass);
    });
}

/// One below the other, also on the first screen.
pub fn cards(ui: &mut Ui, pass: &mut Pass<'_>) {
    let language = pass.language;
    // The newest is the one to read.
    let notices: Vec<Notice> = pass.editor.notices().iter().rev().cloned().collect();
    let models = pass.editor.model_problems();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = theme::S1;
        for (index, text) in models.iter().enumerate() {
            card(ui, Level::Error, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let label = label::TRY_AGAIN.get(language);
                    let mark = format!("notices/model/{index}/retry");
                    if toolbar::button(ui, pass, &mark, label, true, label) {
                        pass.edits.push(Edit::RetryModels);
                    }
                    message(ui, Level::Error, text, |_| {});
                });
            });
        }
        for notice in &notices {
            card(ui, notice.level, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let tip = label::CLOSE.get(language);
                    let close = widgets::icon_button(ui, Icon::Close, tip, true, false);
                    pass.mark(ui, &format!("notices/{}/close", notice.id), &close);
                    if close.clicked() {
                        pass.edits.push(Edit::Dismiss(notice.id));
                    }
                    message(ui, notice.level, notice.text.get(language), |ui| {
                        entity(ui, pass, notice);
                    });
                });
            });
        }
    });
}

/// The sign of its level, and the text with what goes below it.
fn message(ui: &mut Ui, level: Level, text: &str, below: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        let (icon, color) = sign(level);
        ui.allocate_ui(vec2(20.0, theme::ROW), |ui| {
            ui.add_space(2.0);
            ui.centered_and_justified(|ui| icons::show(ui, icon, 18.0, color));
        });
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.add_space(4.0);
            ui.add(egui::Label::new(text).wrap().selectable(true));
            below(ui);
            ui.add_space(2.0);
        });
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
    let link = ui.link(texts::select(language, name_of(pass.editor, entity)));
    pass.mark(ui, &format!("notices/{}/entity", notice.id), &link);
    if link.clicked() {
        pass.edits.push(Edit::Select(Some(entity.clone())));
    }
}

/// A box, tinted if something is wrong.
fn card(ui: &mut Ui, level: Level, contents: impl FnOnce(&mut Ui)) {
    let fill = match level {
        Level::Info => theme::RAISED,
        _ => theme::RAISED.lerp_to_gamma(sign(level).1, 0.08),
    };
    let frame = theme::card()
        .fill(fill)
        .inner_margin(Margin::symmetric(10, 5));
    frame.show(ui, |ui| {
        // A layout from the right takes all the height it is given.
        let width = ui.available_width();
        ui.allocate_ui(vec2(width, 0.0), contents);
        ui.set_min_width(width);
    });
}
