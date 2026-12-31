//! The animations: the packs to download, the files of the project, and the clips
//! of one of them moving, to be dragged to a character.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::Duration;

use egui::{Color32, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use quilha_engine::AssetKind;
use quilha_engine::assets::load_clips;

use super::assets::Assets;
use super::icons::Icon;
use super::widgets::{self, Item};
use super::{Pass, hierarchy, salted, theme};
use crate::film::Film;
use crate::packs::PACKS;
use crate::state::Edit;
use crate::texts::{self, fold, label, note};
use crate::thumbnails::{self, Actor};

/// Of the list of packs and files, at the left.
const LIST: f32 = 300.0;
/// Of one clip.
const TILE: egui::Vec2 = vec2(112.0, 128.0);
const GAP: f32 = 6.0;
/// Between two pictures of a clip that moves.
const STEP: Duration = Duration::from_millis(33);
/// Between two looks for a file that is being read.
const WAIT: Duration = Duration::from_millis(60);

/// A clip on its way to a character. The path starts at the project.
pub struct DraggedClip {
    pub file: String,
    pub clip: String,
}

/// A file, in the size it had when it was read.
struct Shelf {
    bytes: u64,
    /// `None` if it has nothing to show.
    film: Result<Option<Film>, String>,
}

struct Reading {
    file: String,
    bytes: u64,
    end: Receiver<Result<Option<Film>, String>>,
}

#[derive(Default)]
pub struct Library {
    search: String,
    /// Of the file to import, as it is typed.
    path: String,
    /// The file whose clips are shown.
    file: Option<String>,
    clip: Option<String>,
    shelves: HashMap<String, Shelf>,
    reading: Option<Reading>,
    /// How many changes of the library there were when it was last shown.
    changes: u64,
    /// Files from outside of the window, until they can be imported.
    pub dropped: Vec<PathBuf>,
}

impl Library {
    /// Whether a file is being read.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Follows what was downloaded and imported.
    pub fn follow(&mut self, ui: &Ui, pass: &Pass<'_>, assets: &mut Assets) {
        // Here, for the tab may have been closed since.
        self.receive();
        let changes = pass.editor.library_changes();
        if self.changes != changes {
            self.changes = changes;
            self.shelves.clear();
            self.reading = None;
            assets.refresh();
        }
        if self.is_reading() {
            ui.ctx().request_repaint_after(WAIT);
        }
    }

    /// Keeps the file that was being read, if it has ended.
    fn receive(&mut self) {
        let Some(reading) = &self.reading else {
            return;
        };
        let film = match reading.end.try_recv() {
            Ok(film) => film,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the file broke the reader".to_owned()),
        };
        let (file, bytes) = (reading.file.clone(), reading.bytes);
        self.shelves.insert(file, Shelf { bytes, film });
        self.reading = None;
    }

    /// At the right of the tab, from the right.
    pub fn bar(&mut self, ui: &mut Ui, pass: &mut Pass<'_>) {
        let language = pass.language;
        let path = self.path.trim().trim_matches('"').to_owned();
        let text = label::IMPORT.get(language);
        let ready = !path.is_empty();
        let response = widgets::wide_button(ui, Some(Icon::Plus), text, ready, ready, None);
        pass.mark(ui, "library/import", &response);
        let clicked = response.on_hover_text(note::IMPORT_HELP.get(language));
        let width = (ui.available_width() - 480.0).clamp(90.0, 260.0);
        let id = salted(&["library", "path"]);
        let hint = label::IMPORT_PATH.get(language);
        let field = widgets::field(&mut self.path, id).desired_width(width);
        let field = ui.add(field.hint_text(hint));
        pass.mark(ui, "library/path", &field);
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if ready && (clicked.clicked() || entered) {
            pass.edits.push(Edit::Import {
                file: PathBuf::from(path),
            });
            self.path.clear();
        }
        let width = (ui.available_width() - 300.0).clamp(90.0, 200.0);
        let id = salted(&["library", "search"]);
        let hint = label::SEARCH.get(language);
        widgets::search(
            ui,
            pass,
            "library/search",
            id,
            &mut self.search,
            hint,
            width,
        );
    }

    pub fn show(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        ui.add_space(theme::S1);
        let area = ui.available_rect_before_wrap();
        let middle = area.left() + LIST.min(area.width() * 0.4);
        let list = Rect::from_min_max(area.min, pos2(middle, area.bottom()));
        let clips = Rect::from_min_max(pos2(middle + theme::S3, area.top()), area.max);
        ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
            ScrollArea::vertical()
                .id_salt("library list")
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    packs(ui, pass, assets);
                    self.files(ui, pass, assets);
                });
        });
        ui.scope_builder(UiBuilder::new().max_rect(clips), |ui| {
            ScrollArea::vertical()
                .id_salt("library clips")
                .auto_shrink(false)
                .show(ui, |ui| self.clips(ui, pass, assets));
        });
        if let Some(clip) = egui::DragAndDrop::payload::<DraggedClip>(ui.ctx()) {
            hierarchy::drag_label(ui, &clip.clip);
        }
    }

    fn files(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let language = pass.language;
        ui.add_space(theme::S2);
        ui.label(theme::small(label::CLIPS_IN_PROJECT.get(language)));
        if let Some(file) = pass.editor.importing() {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            ui.weak(texts::importing(language, &name));
        }
        let files = assets.of(AssetKind::Clips);
        if !files
            .iter()
            .any(|file| Some(&file.path) == self.file.as_ref())
        {
            self.file = files.first().map(|file| file.path.clone());
            self.clip = None;
        }
        if files.is_empty() {
            ui.weak(note::NO_CLIPS.get(language));
        }
        for file in files {
            let chosen = Some(&file.path) == self.file.as_ref();
            let item = Item::choice(&file.path, chosen);
            let response = item.show(ui, pass, &format!("library/file/{}", file.path));
            let size = texts::size(language, file.bytes);
            let response = response.on_hover_text(format!("{}\n{size}", file.path));
            if response.clicked() && !chosen {
                self.file = Some(file.path.clone());
                self.clip = None;
            }
        }
    }

    /// Reads the file in sight in another thread, for a pack takes longer than a
    /// frame.
    fn read(&mut self, ui: &Ui, pass: &Pass<'_>, file: &str, bytes: u64) {
        if self.is_reading() {
            return;
        }
        let known = self.shelves.get(file);
        if known.is_some_and(|shelf| shelf.bytes == bytes) {
            return;
        }
        let Ok(path) = pass.editor.project().existing(file) else {
            return;
        };
        let (sender, end) = channel();
        thread::spawn(move || {
            let film = load_clips(&path).map(Film::new);
            // Nobody waits for it if the editor was closed.
            let _ = sender.send(film.map_err(|error| error.to_string()));
        });
        self.reading = Some(Reading {
            file: file.to_owned(),
            bytes,
            end,
        });
        ui.ctx().request_repaint_after(WAIT);
    }

    fn clips(&mut self, ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
        let language = pass.language;
        let files = assets.of(AssetKind::Clips);
        let file = files
            .iter()
            .find(|file| Some(&file.path) == self.file.as_ref());
        let Some(file) = file else {
            let help = note::LIBRARY_HELP.get(language);
            return hierarchy::nothing(ui, Icon::Animation, note::NO_MOVES.get(language), help);
        };
        self.read(ui, pass, &file.path, file.bytes);
        let Some(shelf) = self.shelves.get(&file.path) else {
            return;
        };
        let film = match &shelf.film {
            Ok(Some(film)) => film,
            Ok(None) => {
                return hierarchy::nothing(ui, Icon::Animation, note::NO_MOVES.get(language), "");
            }
            Err(error) => {
                let text = texts::clips_error(language, &file.path, error);
                return hierarchy::nothing(ui, Icon::Error, note::NO_MOVES.get(language), &text);
            }
        };
        let search = fold(self.search.trim());
        let found = film.clips().iter().enumerate();
        let found: Vec<_> = found
            .filter(|(_, clip)| fold(&clip.name).contains(&search))
            .collect();
        if found.is_empty() {
            let text = note::NOTHING_FOUND.get(language);
            return hierarchy::nothing(ui, Icon::Search, text, "");
        }
        let whole = ui.available_width();
        let columns = ((whole + GAP) / (TILE.x + GAP)).floor().max(1.0) as usize;
        let lines = found.len().div_ceil(columns) as f32;
        let (_, area) = ui.allocate_space(vec2(whole, lines * (TILE.y + GAP) - GAP));
        let time = ui.input(|input| input.time);
        // The character that is selected plays the clip that is chosen.
        let actor = pass.editor.actor();
        let mut chosen = None;
        for (place, (index, clip)) in found.into_iter().enumerate() {
            let at = vec2(
                (place % columns) as f32 * (TILE.x + GAP),
                (place / columns) as f32 * (TILE.y + GAP),
            );
            let rect = Rect::from_min_size(area.min + at, TILE);
            // Names may be repeated.
            let id = salted(&["clip", &file.path, &index.to_string()]);
            let response = ui.interact(rect, id, Sense::click_and_drag());
            pass.mark(ui, &format!("library/clip/{}", clip.name), &response);
            let selected = self.clip.as_ref() == Some(&clip.name);
            if ui.is_rect_visible(rect) {
                let moves = selected || response.hovered();
                let time = if moves && clip.duration > 0.0 {
                    ui.ctx().request_repaint_after(STEP);
                    (time % f64::from(clip.duration)) as f32
                } else {
                    clip.duration * 0.25
                };
                let fill = match (selected, response.hovered()) {
                    (true, _) => theme::SELECTED,
                    (_, true) => theme::BUTTON,
                    _ => theme::RAISED,
                };
                let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                painter.rect_filled(rect, theme::LARGE_RADIUS, fill);
                let tall = TILE.y - 24.0;
                // Of those with the same name, the first is the one that plays.
                let mut same = film.clips().iter().map(|other| &other.name);
                let first = same.position(|name| *name == clip.name) == Some(index);
                let actor = actor.as_ref().filter(|_| selected && first);
                let picture = actor.and_then(|model| {
                    let actor = Actor {
                        model: model.clone(),
                        clips: file.path.clone(),
                        clip: clip.name.clone(),
                        duration: clip.duration,
                        changes: self.changes,
                    };
                    pass.thumbnails.actor(actor, time)
                });
                if let Some(picture) = picture {
                    let stage = Rect::from_min_size(rect.min, vec2(TILE.x, tall));
                    let whole = thumbnails::SIZE;
                    let wide = stage.aspect_ratio() * whole.1 as f32 / whole.0 as f32;
                    let part = vec2(wide.min(1.0), wide.recip().min(1.0));
                    let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
                    painter.image(picture, stage.shrink(2.0), uv, Color32::WHITE);
                } else {
                    let color = if moves { theme::ACCENT } else { theme::WEAK };
                    for line in film.lines(clip, time) {
                        let ends = line.map(|at| {
                            pos2(rect.center().x + at.x * tall, rect.top() + at.y * tall)
                        });
                        painter.line_segment(ends, Stroke::new(2.0, color));
                    }
                }
                let name = Rect::from_min_max(
                    pos2(rect.left() + 6.0, rect.bottom() - 22.0),
                    rect.max - vec2(4.0, 3.0),
                );
                let font = theme::font(theme::SMALL);
                widgets::line(ui, name, &clip.name, font, theme::TEXT);
            }
            if response.drag_started() {
                let (file, clip) = (file.path.clone(), clip.name.clone());
                egui::DragAndDrop::set_payload(ui.ctx(), DraggedClip { file, clip });
            }
            if response.clicked() {
                chosen = Some(clip.name.clone());
            }
            if response.double_clicked() {
                pass.edits.push(Edit::PlayClip {
                    // Without one, the editor tells what to do.
                    entity: pass.editor.selection().unwrap_or_default().to_owned(),
                    file: file.path.clone(),
                    clip: clip.name.clone(),
                });
            }
            let about = texts::clip_length(language, &clip.name, clip.duration);
            response.on_hover_text(format!("{about}\n{}", note::CLIP_HELP.get(language)));
        }
        if chosen.is_some() {
            self.clip = chosen;
        }
    }
}

fn packs(ui: &mut Ui, pass: &mut Pass<'_>, assets: &Assets) {
    let language = pass.language;
    ui.label(theme::small(label::PACKS.get(language)));
    for pack in &PACKS {
        let place = pack.place();
        let has = assets.of(AssetKind::Clips);
        let has = has.iter().any(|file| file.path == place);
        let fetching = pass.editor.fetching_pack();
        ui.horizontal(|ui| {
            let (text, enabled) = match (has, fetching) {
                (true, _) => (label::PACK_READY, false),
                (_, Some(id)) if id == pack.id => (label::PACK_FETCHING, false),
                (_, fetching) => (label::PACK_FETCH, fetching.is_none()),
            };
            let text = text.get(language);
            let button = widgets::wide_button(ui, None, text, enabled, false, Some(96.0));
            pass.mark(ui, &format!("library/pack/{}", pack.id), &button);
            if button.clicked() {
                pass.edits.push(Edit::FetchPack(pack.id));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(pack.name).truncate());
                let about = texts::pack(language, pack);
                ui.add(egui::Label::new(theme::small(about)).truncate());
            });
        });
    }
}
