//! The scenes, models, materials and images of the project, at the bottom.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use egui::{Rect, Response, ScrollArea, Sense, Ui, pos2, vec2};
use quilha_engine::{Asset, AssetKind, Project};

use super::icons::{self, Icon};
use super::{Pass, hierarchy, salted, theme, toolbar, widgets};
use crate::state::{Edit, material_name};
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
    // Images are many, and would hide the scenes and the models.
    found.sort_by_key(|asset| asset.kind == AssetKind::Image);
    found
}

/// A model, an image or a material on its way to the picture. The path starts at the project.
pub struct DraggedAsset(pub String);

/// Whether a file of the list is placed as a sprite.
pub fn is_image(path: &str) -> bool {
    let end = path.rsplit_once('.').map(|(_, end)| end);
    end.is_some_and(|end| end.eq_ignore_ascii_case("png"))
}

impl Assets {
    /// Looks at the folder again in the next frame.
    pub fn refresh(&mut self) {
        self.looked = None;
    }

    /// Whether the folder is being looked at.
    pub fn is_looking(&self) -> bool {
        self.looking.is_some()
    }

    /// Follows the folder, also while nobody sees the list.
    pub fn look(&mut self, project: &Project, now: f64) {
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

    /// At the right of the tab, from the right.
    pub fn bar(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        for (name, icon, label, lines) in [
            ("lines", Icon::Lines, label::AS_LINES, true),
            ("tiles", Icon::Tiles, label::AS_TILES, false),
        ] {
            let on = pass.shown.lines == lines;
            let response = widgets::icon_button(ui, icon, label.get(language), true, on);
            pass.mark(ui, &format!("assets/{name}"), &response);
            if response.clicked() {
                pass.shown.lines = lines;
            }
        }
        let tip = note::NEW_MATERIAL_HELP.get(language);
        let new = widgets::icon_button(ui, Icon::Plus, tip, true, false);
        pass.mark(ui, "assets/new-material", &new);
        if new.clicked() {
            pass.new_material = true;
        }
        let width = (ui.available_width() - 440.0).clamp(90.0, 260.0);
        let id = salted(&["assets", "search"]);
        let hint = label::SEARCH.get(language);
        widgets::search(ui, pass, "assets/search", id, &mut self.search, hint, width);
        let options = [
            ("assets/all", label::ALL.get(language), None),
            (
                "assets/scenes",
                label::SCENES.get(language),
                Some(AssetKind::Scene),
            ),
            (
                "assets/models",
                label::MODELS.get(language),
                Some(AssetKind::Model),
            ),
            (
                "assets/materials",
                label::MATERIALS.get(language),
                Some(AssetKind::Material),
            ),
            (
                "assets/images",
                label::IMAGES.get(language),
                Some(AssetKind::Image),
            ),
        ];
        if let Some(only) = widgets::choices(ui, pass, &options, self.only) {
            self.only = only;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        let search = fold(self.search.trim());
        let shown: Vec<Asset> = self
            .found
            .iter()
            // Clips only make sense in an `Animation`, where they are chosen.
            .filter(|asset| asset.kind != AssetKind::Clips)
            .filter(|asset| self.only.is_none_or(|only| asset.kind == only))
            .filter(|asset| fold(&asset.path).contains(&search))
            .cloned()
            .collect();
        ui.add_space(theme::S1);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.found.is_empty() {
                let text = note::NO_ASSETS_HELP.get(language);
                hierarchy::nothing(ui, Icon::Folder, note::NO_ASSETS.get(language), text);
            } else if shown.is_empty() {
                hierarchy::nothing(ui, Icon::Search, note::NOTHING_FOUND.get(language), "");
            } else if pass.shown.lines {
                ui.spacing_mut().item_spacing.y = 1.0;
                for asset in &shown {
                    let size = vec2(ui.available_width(), 30.0);
                    let (_, rect) = ui.allocate_space(size);
                    self.cell(ui, pass, asset, rect);
                }
            } else {
                self.tiles(ui, pass, &shown);
            }
        });
        if let Some(file) = egui::DragAndDrop::payload::<DraggedAsset>(ui.ctx()) {
            hierarchy::drag_label(ui, &file.0);
        }
    }

    fn tiles(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, shown: &[Asset]) {
        const LEAST: f32 = 136.0;
        const GAP: f32 = 6.0;
        let whole = ui.available_width();
        let columns = ((whole + GAP) / (LEAST + GAP)).floor().max(1.0);
        // They take all the width, but few files do not become huge.
        let width = ((whole + GAP) / columns - GAP).min(LEAST * 1.25).floor();
        // In a low panel, the names matter more than the whole pictures.
        let room = ui.clip_rect().height() - 2.0;
        let height = ((width * 0.62).round() + 46.0).min(room).max(100.0);
        let lines = shown.len().div_ceil(columns as usize) as f32;
        let size = vec2(whole, lines * (height + GAP) - GAP);
        let (_, area) = ui.allocate_space(size);
        for (index, asset) in shown.iter().enumerate() {
            let column = (index % columns as usize) as f32;
            let line = (index / columns as usize) as f32;
            let at = area.min + vec2(column * (width + GAP), line * (height + GAP));
            self.cell(
                ui,
                pass,
                asset,
                Rect::from_min_size(at, vec2(width, height)),
            );
        }
    }

    /// One file, as a line or as a tile.
    fn cell(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, asset: &Asset, rect: Rect) {
        let language = pass.language;
        let placed = matches!(asset.kind, AssetKind::Model | AssetKind::Image);
        let sense = if placed || asset.kind == AssetKind::Material {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let response = ui.interact(rect, salted(&["asset", &asset.path]), sense);
        pass.mark(ui, &format!("assets/{}", asset.path), &response);
        let button = if pass.shown.lines {
            let size = vec2(26.0, 24.0);
            Rect::from_center_size(rect.right_center() - vec2(20.0, 0.0), size)
        } else {
            Rect::from_min_size(rect.right_top() + vec2(-32.0, 6.0), vec2(26.0, 24.0))
        };
        let act = ui.interact(button, salted(&["use", &asset.path]), Sense::click());
        pass.mark(ui, &format!("assets/{}/use", asset.path), &act);
        if ui.is_rect_visible(rect) {
            self.draw(ui, pass, asset, rect, &response, &act);
        }
        let tip = match asset.kind {
            AssetKind::Model => note::PLACE_HELP,
            AssetKind::Image => note::PLACE_IMAGE_HELP,
            AssetKind::Material => note::MATERIAL_HELP,
            _ => label::OPEN_SCENE,
        };
        let act = act.on_hover_text(tip.get(language));
        let size = texts::size(language, asset.bytes);
        let response = response.on_hover_text(format!("{}\n{size}", asset.path));

        if response.clicked() {
            self.selected = Some(asset.path.clone());
        }
        if response.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), DraggedAsset(asset.path.clone()));
        }
        if act.clicked() || response.double_clicked() {
            if placed {
                pass.place = Some(asset.path.clone());
            } else if asset.kind == AssetKind::Material {
                pass.edits.push(Edit::OpenMaterial(asset.path.clone()));
            } else {
                toolbar::open(pass, &asset.path);
            }
        }
    }

    fn draw(
        &self,
        ui: &mut Ui,
        pass: &mut Pass<'_>,
        asset: &Asset,
        rect: Rect,
        response: &Response,
        act: &Response,
    ) {
        let selected = self.selected.as_ref() == Some(&asset.path);
        let hot = response.hovered() || act.hovered();
        let fill = match (selected, hot, pass.shown.lines) {
            (true, _, _) => theme::SELECTED,
            (_, true, _) => theme::BUTTON,
            (_, _, true) => egui::Color32::TRANSPARENT,
            _ => theme::RAISED,
        };
        ui.painter().rect_filled(rect, theme::LARGE_RADIUS, fill);
        let (parent, name) = asset.path.rsplit_once('/').unwrap_or(("", &asset.path));
        // The sign and the picture tell what it is.
        let name = material_name(name);
        let (weak, bright) = if selected {
            (theme::TEXT, theme::BRIGHT)
        } else {
            (theme::WEAK, theme::TEXT)
        };
        let (body, small) = (theme::font(theme::BODY), theme::font(theme::SMALL));
        let look = match asset.kind {
            AssetKind::Model => icons::MODEL,
            AssetKind::Image => icons::IMAGE,
            AssetKind::Material => icons::MATERIAL,
            _ => icons::SCENE,
        };
        if pass.shown.lines {
            let at = pos2(rect.left() + 18.0, rect.center().y);
            icons::paint(ui.painter(), look.0, at, 18.0, look.1);
            let left = rect.left() + 36.0;
            let end = rect.right() - 44.0;
            let middle = left + ((end - left) * 0.42).min(420.0);
            let column = |from: f32, to: f32| {
                Rect::from_min_max(pos2(from, rect.top()), pos2(to, rect.bottom()))
            };
            let size = texts::size(pass.language, asset.bytes);
            let at = pos2(end, rect.center().y);
            let align = egui::Align2::RIGHT_CENTER;
            ui.painter().text(at, align, size, small.clone(), weak);
            widgets::line(ui, column(left, middle - 12.0), name, body, bright);
            widgets::folder(ui, column(middle, end - 76.0), parent, small, weak);
        } else {
            let picture = Rect::from_min_max(
                rect.min + vec2(4.0, 4.0),
                pos2(rect.right() - 4.0, rect.bottom() - 44.0),
            );
            thumbnail(ui, pass, asset, picture, look);
            let left = rect.left() + 8.0;
            let line = |top: f32| {
                Rect::from_min_max(pos2(left, top), pos2(rect.right() - 6.0, top + 18.0))
            };
            widgets::line(ui, line(rect.bottom() - 41.0), name, body, bright);
            widgets::folder(ui, line(rect.bottom() - 22.0), parent, small, weak);
        }
        if hot || act.has_focus() {
            let fill = if act.hovered() || act.has_focus() {
                theme::MAIN
            } else {
                theme::PRESSED
            };
            ui.painter().rect_filled(act.rect, theme::RADIUS, fill);
            let icon = match asset.kind {
                AssetKind::Scene => Icon::Open,
                AssetKind::Material => Icon::Rename,
                _ => Icon::Plus,
            };
            let at = act.rect.center();
            icons::paint(ui.painter(), icon, at, 16.0, theme::BRIGHT);
        }
    }
}

/// How a file looks, or the sign of its kind until that is known.
pub fn thumbnail(
    ui: &mut Ui,
    pass: &mut Pass<'_>,
    asset: &Asset,
    rect: Rect,
    (icon, color): (Icon, egui::Color32),
) {
    let round = theme::RADIUS;
    if let Some(texture) = pass.thumbnails.get(asset) {
        // The middle of it, at whatever shape there is room for.
        let whole = crate::thumbnails::SIZE;
        let wanted = rect.aspect_ratio() / (whole.0 as f32 / whole.1 as f32);
        let part = vec2(wanted.min(1.0), wanted.recip().min(1.0));
        let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
        let picture = egui::epaint::RectShape::filled(rect, round, egui::Color32::WHITE);
        ui.painter().add(picture.with_texture(texture, uv));
        return;
    }
    ui.painter().rect_filled(rect, round, theme::DEEP);
    let size = (rect.height() * 0.46).clamp(24.0, 40.0).round();
    let color = color.gamma_multiply(0.8);
    icons::paint(ui.painter(), icon, rect.center(), size, color);
}
