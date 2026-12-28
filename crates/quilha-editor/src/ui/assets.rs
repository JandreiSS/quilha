//! The scenes and models of the project, at the bottom.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use egui::{Align, Align2, FontId, Layout, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use quilha_engine::{Asset, AssetKind, Project};

use super::{Pass, hierarchy, salted, theme, toolbar, widgets};
use crate::state::Edit;
use crate::texts::{self, fold, label, note};

/// Seconds between two looks at the folder.
const REST: f64 = 5.0;

#[derive(Default)]
pub struct Assets {
    found: Vec<Asset>,
    looked: Option<f64>,
    /// The next `found`. A large folder takes longer than a frame.
    looking: Option<Receiver<Vec<Asset>>>,
    search: String,
    only: Option<AssetKind>,
    selected: Option<String>,
}

fn list(project: &Project) -> Vec<Asset> {
    let mut found = project.assets();
    found.retain(|asset| asset.kind != AssetKind::Script);
    found
}

/// A model on its way to the picture. The path starts at the project.
pub struct DraggedModel(pub String);

impl Assets {
    /// Looks at the folder again in the next frame.
    pub fn refresh(&mut self) {
        self.looked = None;
    }

    /// Whether the folder is being looked at.
    pub fn is_looking(&self) -> bool {
        self.looking.is_some()
    }

    fn look(&mut self, project: &Project, now: f64) {
        match self.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok(found)) => {
                self.found = found;
                self.looking = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.looking = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match self.looked {
            Some(looked) if now - looked <= REST || self.is_looking() => return,
            // There is a list to show meanwhile.
            Some(_) => {
                let (sender, found) = channel();
                let project = project.clone();
                thread::spawn(move || {
                    // Nobody waits for it if the editor was closed.
                    let _ = sender.send(list(&project));
                });
                self.looking = Some(found);
            }
            None => {
                self.found = list(project);
                self.looking = None;
            }
        }
        self.looked = Some(now);
    }

    pub fn of(&self, kind: AssetKind) -> Vec<&Asset> {
        let found = self.found.iter();
        found.filter(|asset| asset.kind == kind).collect()
    }

    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        let now = ui.input(|input| input.time);
        self.look(pass.editor.project(), now);
        ui.horizontal(|ui| {
            ui.label(theme::title(label::ASSETS.get(language)));
            ui.add_space(8.0);
            for (name, label, only) in [
                ("all", label::ALL.get(language), None),
                (
                    "scenes",
                    label::SCENES.get(language),
                    Some(AssetKind::Scene),
                ),
                (
                    "models",
                    label::MODELS.get(language),
                    Some(AssetKind::Model),
                ),
            ] {
                let response = ui.selectable_label(self.only == only, label);
                pass.mark(ui, &format!("assets/{name}"), &response);
                if response.clicked() {
                    self.only = only;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let width = ui.available_width().min(260.0);
                let search = widgets::field(&mut self.search, salted(&["assets", "search"]))
                    .hint_text(label::SEARCH.get(language))
                    .desired_width(width);
                let search = ui.add(search);
                pass.mark(ui, "assets/search", &search);
            });
        });

        let search = fold(self.search.trim());
        let shown: Vec<Asset> = self
            .found
            .iter()
            .filter(|asset| self.only.is_none_or(|only| asset.kind == only))
            .filter(|asset| fold(&asset.path).contains(&search))
            .cloned()
            .collect();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            if shown.is_empty() {
                ui.weak(if self.found.is_empty() {
                    note::NO_ASSETS.get(language)
                } else {
                    note::NOTHING_FOUND.get(language)
                });
            }
            for asset in &shown {
                self.row(ui, pass, asset);
            }
        });
        if let Some(model) = egui::DragAndDrop::payload::<DraggedModel>(ui.ctx()) {
            hierarchy::drag_label(ui, &model.0);
        }
    }

    fn row(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, asset: &Asset) {
        let language = pass.language;
        let is_model = asset.kind == AssetKind::Model;
        let sense = if is_model {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 30.0));
        let response = ui.interact(rect, salted(&["asset", &asset.path]), sense);
        pass.mark(ui, &format!("assets/{}", asset.path), &response);
        let selected = self.selected.as_ref() == Some(&asset.path);
        if selected || response.hovered() {
            let fill = if selected {
                theme::SELECTED
            } else {
                theme::BUTTON
            };
            ui.painter().rect_filled(rect, theme::RADIUS, fill);
        }

        // Columns: name, folder, kind, size and what can be done.
        const ACTION: f32 = 150.0;
        const SIZE: f32 = 80.0;
        const KIND: f32 = 70.0;
        let action = rect.right() - ACTION;
        let size = action - SIZE;
        let kind = size - KIND;
        let left = rect.left() + 8.0;
        let folder = left + (kind - left) * 0.42;
        let weak = if selected { theme::TEXT } else { theme::WEAK };
        let (parent, name) = asset.path.rsplit_once('/').unwrap_or(("", &asset.path));
        let cell = |from: f32, to: f32, text: &str, color| {
            let room = (to - from - 12.0).max(10.0);
            let text = RichText::new(text).color(color);
            let galley = egui::WidgetText::from(text).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                room,
                egui::TextStyle::Body,
            );
            let at = pos2(from, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(at, galley, color);
        };
        cell(
            left,
            folder,
            name,
            if selected { theme::BRIGHT } else { theme::TEXT },
        );
        cell(folder, kind, parent, weak);
        cell(kind, size, texts::asset(asset.kind).get(language), weak);
        ui.painter().text(
            pos2(action - 16.0, rect.center().y),
            Align2::RIGHT_CENTER,
            texts::size(language, asset.bytes),
            FontId::proportional(15.0),
            weak,
        );

        let button = Rect::from_min_max(pos2(action, rect.top() + 1.0), rect.max - vec2(2.0, 1.0));
        let mut act = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| {
            let (label, tip) = if is_model {
                (label::PLACE.get(language), note::PLACE_HELP.get(language))
            } else {
                (label::OPEN.get(language), label::OPEN_SCENE.get(language))
            };
            let mark = format!("assets/{}/use", asset.path);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                act = toolbar::button(ui, pass, &mark, label, true, tip);
            });
        });

        if response.clicked() {
            self.selected = Some(asset.path.clone());
        }
        if response.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), DraggedModel(asset.path.clone()));
        }
        if act || response.double_clicked() {
            if is_model {
                pass.place = Some(asset.path.clone());
            } else {
                let path = asset.path.clone();
                pass.edits.push(Edit::Open {
                    path,
                    discard: false,
                });
            }
        }
    }
}
