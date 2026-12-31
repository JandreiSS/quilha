//! Small pictures of the models, images, materials and scenes in the list of files,
//! and the one of the material that is open.
//!
//! They are drawn by another thread with a renderer of its own, one at a time and
//! only the ones in sight, so the view never waits for them.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, SystemTime};

use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use quilha_engine::assets::{load_gltf, referenced_files};
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{
    Camera, Gpu, Material, Object, OffscreenTarget, Renderer, RgbaImage, Scene, Shape, Sky, Sun,
    View,
};
use quilha_engine::scene::{
    ComponentData, Document, MaterialFile, Preview, Problem, RecipeKind, SceneError, Texture,
    light_path, material_images,
};
use quilha_engine::{Asset, AssetKind, Project, rest_poses, upload_model};

use crate::flat;
use crate::state::Watched;

/// In pixels.
pub const SIZE: (u32, u32) = (320, 200);
/// Between two looks for a picture that is on its way.
const WAIT: Duration = Duration::from_millis(60);
/// Seconds between two looks at the date of a file.
const LOOK: f64 = 2.0;
/// Without work, the thread ends and frees what it has on the GPU.
const IDLE: Duration = Duration::from_secs(5);
/// What was sent to a renderer stays there, so it is replaced after this many.
const MOST_DRAWN: u32 = 12;
/// Files in the folder of the cache, about 0.2 MB each.
const MOST_KEPT: usize = 400;
/// Changes with how the pictures are drawn, or older ones would be used.
const LOOKS: u32 = 3;
const MAGIC: &[u8; 8] = b"QUILHAT1";

/// Seconds that a picture out of sight is kept for.
const KEEP: f64 = 60.0;
/// Pictures on the GPU, about 0.25 MB each. The ones in sight always stay.
const MOST_HELD: usize = 200;

/// What tells one version of a file from another.
type Stamp = (u64, Option<SystemTime>);

/// Another file that a picture depends on. `None` while there is no such file.
type Need = (PathBuf, Option<Stamp>);

fn stamp_of(file: &Path) -> Option<Stamp> {
    let data = fs::metadata(file).ok()?;
    Some((data.len(), data.modified().ok()))
}

struct Job {
    asset: Asset,
    file: PathBuf,
    stamp: Stamp,
}

/// What a material is shown on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solid {
    Sphere,
    Cube,
    Plane,
}

impl Solid {
    /// What suits a material: a leaf is flat.
    pub fn of(material: &MaterialFile) -> Self {
        match &material.texture {
            Texture::Recipe(recipe) if recipe.kind == RecipeKind::Leaf => Self::Plane,
            _ => Self::Sphere,
        }
    }
}

/// The material that is open, as it is now.
#[derive(Clone, PartialEq)]
pub struct Live {
    /// Where it is, to find its images.
    pub file: PathBuf,
    pub material: MaterialFile,
    /// What they were when last looked at: they change by the same names.
    pub images: Watched,
    /// Has less detail and comes sooner.
    pub draft: bool,
    pub solid: Solid,
}

/// A character that a clip moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// Both from the folder of the project.
    pub model: String,
    pub clips: String,
    pub clip: String,
    /// Seconds.
    pub duration: f32,
    /// Another one when the files may have changed.
    pub changes: u64,
}

/// Pictures per second of an [`Actor`], unless they would be too many.
const RATE: f32 = 12.0;
const MOST_FRAMES: f32 = 36.0;

impl Actor {
    /// Seconds of each picture.
    fn times(&self) -> Vec<f32> {
        let count = (self.duration * RATE).ceil().clamp(1.0, MOST_FRAMES);
        let step = self.duration / count;
        (0..count as usize).map(|at| at as f32 * step).collect()
    }
}

/// What the thread is asked for.
enum Ask {
    File(Job),
    Live(Live),
    Actor(Actor),
}

struct Done {
    image: Option<RgbaImage>,
    /// Of an [`Actor`], one after the other. Empty if it cannot be shown.
    frames: Vec<RgbaImage>,
    needs: Vec<Need>,
}

struct Known {
    /// Of the file, when it was last looked at.
    stamp: Stamp,
    /// When it and its needs were all looked at.
    looked: f64,
    /// How many of these were already looked at in this turn.
    turn: usize,
    needs: Vec<Need>,
    /// Of the file that `texture` shows, or that cannot be drawn.
    done: Option<Stamp>,
    /// The thread ended with this one in its hands.
    broke: bool,
    texture: Option<TextureHandle>,
    seen: f64,
}

struct Worker {
    jobs: Sender<Ask>,
    done: Receiver<Done>,
}

/// Off by default: nothing is drawn nor read.
#[derive(Default)]
pub struct Thumbnails {
    on: bool,
    cache: Option<PathBuf>,
    known: HashMap<String, Known>,
    worker: Option<Worker>,
    /// What the thread is at.
    current: Option<(String, Stamp)>,
    /// The open material: what is wanted, what the thread is at and what is shown.
    wanted: Option<Live>,
    drawing: Option<Live>,
    live: Option<(Live, Option<TextureHandle>)>,
    /// The thread ended with it in its hands.
    live_broke: bool,
    /// The character that moves, as the open material. Drawn once, then repeated.
    wanted_actor: Option<Actor>,
    drawing_actor: Option<Actor>,
    actor: Option<(Actor, Vec<TextureHandle>)>,
    /// The first one in sight without a picture.
    next: Option<Job>,
    /// The folder of the project of this frame.
    project: Option<Project>,
    busy: bool,
    /// The one in sight that waits for a look for longer. The disk is too slow for
    /// more than a file per frame.
    due: Option<(f64, Asset)>,
    /// Files in sight that are new or have another size.
    fresh: usize,
    /// Some of them are left for the next frame.
    more: bool,
    time: f64,
    swept: f64,
    ctx: Option<Context>,
}

impl Thumbnails {
    /// Without a cache, everything is drawn again each time.
    pub fn on(cache: Option<PathBuf>) -> Self {
        Self {
            on: true,
            cache,
            ..Self::default()
        }
    }

    /// Starts a frame. While `busy`, no picture is asked for.
    pub fn begin(&mut self, ctx: &Context, project: &Project, busy: bool) {
        if !self.on {
            return;
        }
        self.busy = busy;
        self.next = None;
        self.wanted = None;
        self.wanted_actor = None;
        self.due = None;
        self.fresh = 0;
        self.time = ctx.input(|input| input.time);
        if self.project.is_none() {
            self.project = Some(project.clone());
            self.ctx = Some(ctx.clone());
        }
        self.receive(ctx);
    }

    fn receive(&mut self, ctx: &Context) {
        let Some(worker) = &self.worker else {
            self.drawing = None;
            self.drawing_actor = None;
            return;
        };
        if self.is_free() {
            return;
        }
        let done = match worker.done.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(done) => Some(done),
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                None
            }
        };
        if let Some(actor) = self.drawing_actor.take() {
            // One that breaks the thread is not asked for again.
            let frames = done.map_or(Vec::new(), |done| done.frames);
            let frames = frames.iter().map(|image| texture(ctx, "actor", image));
            self.actor = Some((actor, frames.collect()));
            return;
        }
        if let Some(live) = self.drawing.take() {
            // As below: it is asked for again, once.
            self.live_broke = done.is_none() && !self.live_broke;
            if self.live_broke {
                return;
            }
            let image = done.and_then(|done| done.image);
            let texture = image.map(|image| texture(ctx, "material", &image));
            // The last picture is better than none.
            let last = self.live.take().and_then(|(_, texture)| texture);
            self.live = Some((live, texture.or(last)));
            return;
        }
        if let Some((path, stamp)) = self.current.take()
            && let Some(known) = self.known.get_mut(&path)
        {
            let Some(Done { image, needs, .. }) = done else {
                // It may have ended for having nothing to do just as it was asked.
                // Twice in a row, it is the file that breaks it.
                if known.broke {
                    known.done = Some(stamp);
                }
                known.broke = !known.broke;
                return;
            };
            let texture = image.map(|image| texture(ctx, &path, &image));
            known.done = Some(stamp);
            known.broke = false;
            known.needs = needs;
            // The last picture is better than none, as while a file is written.
            known.texture = texture.or(known.texture.take());
        }
    }

    /// The picture of a file in sight. `None` until there is one.
    pub fn get(&mut self, asset: &Asset) -> Option<TextureId> {
        let project = self.project.as_ref().filter(|_| self.on)?;
        if !self.known.contains_key(&asset.path) {
            let known = Known {
                stamp: (asset.bytes, None),
                looked: f64::NEG_INFINITY,
                turn: 0,
                needs: Vec::new(),
                done: None,
                broke: false,
                texture: None,
                seen: self.time,
            };
            self.known.insert(asset.path.clone(), known);
        }
        let known = self.known.get_mut(&asset.path)?;
        known.seen = self.time;
        if known.stamp.0 != asset.bytes {
            known.looked = f64::NEG_INFINITY;
            known.turn = 0;
        }
        let new = known.looked == f64::NEG_INFINITY;
        self.fresh += usize::from(new);
        let first = self
            .due
            .as_ref()
            .is_none_or(|(looked, _)| known.looked < *looked);
        if first && self.time - known.looked > LOOK {
            self.due = Some((known.looked, asset.clone()));
        }
        if !new
            && known.done != Some(known.stamp)
            && self.next.is_none()
            && let Ok(file) = project.existing(&asset.path)
        {
            self.next = Some(Job {
                asset: asset.clone(),
                file,
                stamp: known.stamp,
            });
        }
        known.texture.as_ref().map(TextureHandle::id)
    }

    /// The picture of the material that is open. The last one there was, until there
    /// is one of `live`. Asked for in each frame that shows it.
    pub fn material(&mut self, live: Live) -> Option<TextureId> {
        if !self.on {
            return None;
        }
        let shown = self.live.as_ref();
        let current = shown.is_some_and(|(shown, _)| *shown == live);
        // Another material has another picture.
        let same = shown.is_some_and(|(shown, _)| shown.file == live.file);
        if !current {
            self.wanted = Some(live);
        }
        let texture = self.live.as_ref().filter(|_| same)?.1.as_ref();
        texture.map(TextureHandle::id)
    }

    fn is_free(&self) -> bool {
        self.current.is_none() && self.drawing.is_none() && self.drawing_actor.is_none()
    }

    /// The picture of a character at a time of its clip. `None` until all of them are
    /// drawn, and if they cannot be. Asked for in each frame that shows it.
    pub fn actor(&mut self, actor: Actor, time: f32) -> Option<TextureId> {
        if !self.on {
            return None;
        }
        let Some((_, frames)) = self.actor.as_ref().filter(|(shown, _)| *shown == actor) else {
            self.wanted_actor = Some(actor);
            return None;
        };
        let part = time / actor.duration.max(f32::MIN_POSITIVE);
        let at = (part * frames.len() as f32) as usize;
        frames
            .get(at.min(frames.len().checked_sub(1)?))
            .map(TextureHandle::id)
    }

    /// Looks at one file of the one that waits for longer: its own or, when that
    /// is as it was, the next one that it needs.
    fn look(&mut self) {
        let (Some((_, asset)), Some(project)) = (self.due.take(), &self.project) else {
            return;
        };
        let Some(known) = self.known.get_mut(&asset.path) else {
            return;
        };
        let new = known.looked == f64::NEG_INFINITY;
        let changed = if known.turn == 0 {
            let file = project.existing(&asset.path).ok();
            let modified = file.and_then(|file| stamp_of(&file)?.1);
            let stamp = (asset.bytes, modified);
            let changed = new || known.stamp != stamp;
            known.stamp = stamp;
            changed
        } else {
            let need = known.needs.get(known.turn - 1);
            let changed = need.is_some_and(|(file, stamp)| stamp_of(file) != *stamp);
            if changed {
                known.done = None;
            }
            changed
        };
        known.turn += 1;
        if changed || known.turn > known.needs.len() {
            known.turn = 0;
            known.looked = self.time;
        }
        self.more = self.fresh > usize::from(new);
        if known.done != Some(known.stamp)
            && self.next.is_none()
            && let Ok(file) = project.existing(&asset.path)
        {
            let stamp = known.stamp;
            self.next = Some(Job { asset, file, stamp });
        }
    }

    /// Ends a frame: asks for a picture if none is on its way.
    pub fn end(&mut self) {
        self.more = false;
        self.look();
        if self.time - self.swept > LOOK {
            self.swept = self.time;
            self.sweep();
        }
        let free = self.is_free();
        // It is what one is looking at, also while a control is dragged.
        if free && let Some(live) = self.wanted.clone() {
            if self.send(Ask::Live(live.clone())) {
                self.drawing = Some(live);
            }
        } else if free && let Some(actor) = self.wanted_actor.clone() {
            if self.send(Ask::Actor(actor.clone())) {
                self.drawing_actor = Some(actor);
            }
        } else if free
            && !self.busy
            && let Some(job) = self.next.take()
        {
            let current = (job.asset.path.clone(), job.stamp);
            if self.send(Ask::File(job)) {
                self.current = Some(current);
            }
        }
        // To look again is not worth waking the window for.
        if (!self.is_free() || self.more)
            && let Some(ctx) = &self.ctx
        {
            ctx.request_repaint_after(WAIT);
        }
    }

    /// Whether the thread has it. If there cannot be one, there are no pictures.
    fn send(&mut self, job: Ask) -> bool {
        let sent = match &self.worker {
            Some(worker) => worker.jobs.send(job).map_err(|error| error.0),
            None => Err(job),
        };
        // It may have ended for having nothing to do.
        let sent = sent.or_else(|job| {
            self.worker = start(self.project.clone(), self.cache.clone());
            let worker = self.worker.as_ref().ok_or(())?;
            worker.jobs.send(job).map_err(|_| ())
        });
        self.on = sent.is_ok();
        self.on
    }

    /// Forgets what is out of sight for long, as the files that are gone.
    fn sweep(&mut self) {
        let time = self.time;
        self.known.retain(|_, known| time - known.seen <= KEEP);
        let textures = |known: &&Known| known.texture.is_some();
        let held = self.known.values().filter(textures).count();
        if held <= MOST_HELD {
            return;
        }
        let hidden = self.known.iter().filter(|(_, known)| known.seen < time);
        let mut hidden: Vec<(f64, String)> = hidden
            .filter(|(_, known)| known.texture.is_some())
            .map(|(path, known)| (known.seen, path.clone()))
            .collect();
        // By name among those of the same time, for it to be always the same ones.
        hidden.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, path) in hidden.into_iter().take(held - MOST_HELD) {
            self.known.remove(&path);
        }
    }

    /// Whether a picture is on its way.
    pub fn is_waiting(&self) -> bool {
        !self.is_free()
            || self.next.is_some()
            || self.wanted.is_some()
            || self.wanted_actor.is_some()
            || self.more
    }
}

fn texture(ctx: &Context, name: &str, image: &RgbaImage) -> TextureHandle {
    let size = [image.width() as usize, image.height() as usize];
    let image = ColorImage::from_rgba_unmultiplied(size, image);
    ctx.load_texture(name, image, TextureOptions::LINEAR)
}

fn start(project: Option<Project>, cache: Option<PathBuf>) -> Option<Worker> {
    let project = project?;
    let (jobs, asked) = channel::<Ask>();
    let (told, done) = channel();
    let thread = thread::Builder::new().name("thumbnails".to_owned());
    let work = move || {
        if let Some(cache) = &cache {
            prune(cache);
        }
        let mut studio: Option<Studio> = None;
        while let Ok(ask) = asked.recv_timeout(IDLE) {
            let job = match ask {
                Ask::File(job) => job,
                Ask::Live(live) => {
                    if studio.is_none() {
                        studio = Studio::new();
                    }
                    let image = studio.as_mut().and_then(|it| it.live(&live));
                    let (needs, frames) = (Vec::new(), Vec::new());
                    let done = Done {
                        image,
                        frames,
                        needs,
                    };
                    if told.send(done).is_err() {
                        return;
                    }
                    continue;
                }
                Ask::Actor(actor) => {
                    if studio.as_ref().is_none_or(|it| it.drawn >= MOST_DRAWN) {
                        studio = Studio::new();
                    }
                    let frames = studio.as_mut().and_then(|it| it.actor(&project, &actor));
                    let done = Done {
                        image: None,
                        frames: frames.unwrap_or_default(),
                        needs: Vec::new(),
                    };
                    if told.send(done).is_err() {
                        return;
                    }
                    continue;
                }
            };
            // Before they are read: what changes meanwhile is seen as a change.
            let needs = needs(&project, &job);
            let kept = cache.as_ref().map(|cache| place(cache, &job, &needs));
            let mut image = kept.as_deref().and_then(read);
            if image.is_none() {
                if studio.as_ref().is_none_or(|it| it.drawn >= MOST_DRAWN) {
                    studio = Studio::new();
                }
                let drawn = studio.as_mut().and_then(|it| it.draw(&project, &job));
                let whole = drawn.as_ref().is_some_and(|(_, whole)| *whole);
                image = drawn.map(|(image, _)| image);
                if let (true, Some(image), Some(path)) = (whole, &image, &kept)
                    && let Err(error) = write(path, image)
                {
                    tracing::debug!("could not keep {}: {error}", path.display());
                }
            }
            let frames = Vec::new();
            let done = Done {
                image,
                frames,
                needs,
            };
            if told.send(done).is_err() {
                return;
            }
        }
        // What is asked for from now on is for another thread. To free the studio
        // takes long.
        drop(asked);
        drop(studio);
    };
    match thread.spawn(work) {
        Ok(_) => Some(Worker { jobs, done }),
        Err(error) => {
            tracing::warn!("could not start drawing the pictures of the files: {error}");
            None
        }
    }
}

/// What the picture depends on besides the file itself.
fn needs(project: &Project, job: &Job) -> Vec<Need> {
    let mut models = Vec::new();
    let mut needs = Vec::new();
    // One that cannot be read has none that are known.
    let images = |material: &Path| material_images(material).unwrap_or_default();
    match job.asset.kind {
        AssetKind::Model => models.push(job.file.clone()),
        AssetKind::Material => {
            if allowed(project, &job.file).is_some() {
                needs.extend(images(&job.file));
            }
        }
        AssetKind::Scene => {
            let Ok(document) = Document::open(&job.file) else {
                return Vec::new();
            };
            // A scene does not make it look outside of the project.
            let outside = |error: &SceneError| matches!(error.problem, Problem::OutsideProject(_));
            let checked = project.check_references(&document);
            if checked.is_err_and(|errors| errors.0.iter().any(outside)) {
                return Vec::new();
            }
            needs.push(light_path(&job.file));
            let folder = job.file.parent().unwrap_or(Path::new(""));
            for data in document.entities().iter().flat_map(|it| &it.components) {
                if let ComponentData::Sprite(sprite) = data {
                    needs.push(folder.join(&sprite.image));
                }
                if let ComponentData::Surface(surface) = data {
                    for material in surface.paths().map(|path| folder.join(path)) {
                        needs.extend(images(&material));
                        needs.push(material);
                    }
                }
                if let ComponentData::Model(model) = data {
                    let file = folder.join(&model.path);
                    if !models.contains(&file) {
                        needs.push(file.clone());
                        models.push(file);
                    }
                }
                for (_, file) in data.clip_files() {
                    needs.push(folder.join(file));
                }
            }
        }
        AssetKind::Script | AssetKind::Image | AssetKind::Clips => {}
    }
    let stamped = |file: PathBuf| {
        let stamp = stamp_of(&file);
        (file, stamp)
    };
    let mut needs: Vec<Need> = needs.into_iter().map(stamped).collect();
    for model in models {
        let others = referenced_files(&model).unwrap_or_default();
        needs.extend(others.into_iter().map(stamped));
    }
    needs
}

/// The material in a file, if it keeps to the project.
fn allowed(project: &Project, file: &Path) -> Option<MaterialFile> {
    let (material, _) = MaterialFile::open(file).ok()?;
    project.check_material(file, &material).ok()?;
    Some(material)
}

/// Where the pictures are drawn, apart from the view.
struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    target: OffscreenTarget,
    drawn: u32,
    /// What the material that is open is shown on. It frees what it does not show.
    stand: Option<(PathBuf, Solid, Preview)>,
    /// As they are in the stand.
    images: Watched,
    /// The last character shown, to play other clips without being sent again.
    actor: Option<(PathBuf, (Stamp, u64), Preview)>,
}

impl Studio {
    fn new() -> Option<Self> {
        let made = || {
            let gpu = Gpu::headless()?;
            let renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
            let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1)?;
            Ok(Self {
                gpu,
                renderer,
                target,
                drawn: 0,
                stand: None,
                images: Vec::new(),
                actor: None,
            })
        };
        let made: Result<Self, quilha_engine::render::RenderError> = made();
        made.inspect_err(|error| tracing::warn!("no pictures of the files: {error}"))
            .ok()
    }

    /// Also whether nothing is missing in it.
    fn draw(&mut self, project: &Project, job: &Job) -> Option<(RgbaImage, bool)> {
        self.drawn += 1;
        let (scene, whole) = match job.asset.kind {
            AssetKind::Model => (self.model(&job.file)?, true),
            AssetKind::Scene => self.scene(project, &job.file)?,
            AssetKind::Image => self.image(&job.file)?,
            AssetKind::Material => {
                let material = allowed(project, &job.file)?;
                let solid = Solid::of(&material);
                self.forget_images();
                self.material(&job.file, &material, false, solid)?
            }
            AssetKind::Script | AssetKind::Clips => return None,
        };
        Some((self.capture(&scene, &job.asset.path)?, whole))
    }

    fn capture(&mut self, scene: &Scene, name: &str) -> Option<RgbaImage> {
        let view = View::Scene(scene);
        let drawn = self.target.capture(&self.gpu, &mut self.renderer, view);
        drawn
            .inspect_err(|error| tracing::debug!("{name}: {error}"))
            .ok()
    }

    fn live(&mut self, live: &Live) -> Option<RgbaImage> {
        if self.images != live.images {
            self.forget_images();
            self.images.clone_from(&live.images);
        }
        let (scene, _) = self.material(&live.file, &live.material, live.draft, live.solid)?;
        self.capture(&scene, "material")
    }

    /// What the stand has is read again.
    fn forget_images(&mut self) {
        if let Some((file, _, preview)) = &mut self.stand
            && let Some(name) = file.file_name().and_then(|name| name.to_str())
        {
            preview.reload_material(name);
        }
    }

    /// Something of one meter covered by it.
    fn material(
        &mut self,
        file: &Path,
        material: &MaterialFile,
        draft: bool,
        solid: Solid,
    ) -> Option<(Scene, bool)> {
        let name = file.file_name()?.to_str()?;
        // The flat one faces the camera.
        let (shape, turn) = match solid {
            Solid::Sphere => ("Sphere", "0, 0, 0"),
            Solid::Cube => ("Cube", "0, 0, 0"),
            Solid::Plane => ("Plane", "62, 36, 0"),
        };
        let mut preview = match self.stand.take() {
            Some((known, on, preview)) if known == file && on == solid => preview,
            other => {
                let text = format!(
                    "(version: 1, entities: [(id: \"stand\", components: [\
                     Transform(rotation: ({turn})), Shape({shape}), Surface(path: {name:?})])])"
                );
                // In memory only, beside the material for its path to hold.
                let document = Document::from_text(&text, &file.with_file_name("stand.ron"));
                let mut preview = Preview::new(&document.ok()?);
                if let Some((_, _, old)) = other {
                    // What it had on the GPU is freed.
                    preview.replace(old);
                }
                preview
            }
        };
        let (gpu, renderer) = (&self.gpu, &mut self.renderer);
        // An image that is corrected is read again.
        preview.retry_models();
        let shown = preview.show_material(name, material, draft, gpu, renderer);
        shown.ok()?;
        while preview.load(gpu, renderer).ok()? {
            thread::sleep(Duration::from_millis(1));
        }
        let whole = preview.material_errors().is_empty();
        let half = Vec3::splat(0.5);
        let mut scene = on_the_floor(-half, half);
        let things = preview.scene(None);
        scene.objects.extend(things.objects);
        scene.meshes = things.meshes;
        self.stand = Some((file.to_owned(), solid, preview));
        Some((scene, whole))
    }

    /// All of the pictures of a character. `None` if anything is wrong with it.
    fn actor(&mut self, project: &Project, actor: &Actor) -> Option<Vec<RgbaImage>> {
        let file = project.existing(&actor.model).ok()?;
        // In memory only, beside the model for its path to hold.
        let beside = file.with_file_name("actor.ron");
        let clips = project.clips_path(&beside, &actor.clips).ok()?;
        let (name, clip) = (file.file_name()?.to_str()?, &actor.clip);
        let text = format!(
            "(version: 1, entities: [(id: \"actor\", components: [Transform(), \
             Model(path: {name:?}), Animation(file: {clips:?}, clip: {clip:?})])])"
        );
        let document = Document::from_text(&text, &beside).ok()?;
        project.check_references(&document).ok()?;
        let stamp = (stamp_of(&file)?, actor.changes);
        let mut preview = match self.actor.take() {
            Some((known, then, mut preview)) if known == file && then == stamp => {
                preview.sync(&document);
                preview
            }
            _ => {
                // The last one stays in the renderer.
                self.drawn += 1;
                Preview::new(&document)
            }
        };
        while preview.load(&self.gpu, &mut self.renderer).ok()? {
            thread::sleep(Duration::from_millis(1));
        }
        let whole = preview.model_errors().is_empty() && preview.clip_errors().is_empty();
        let bounds = preview.bounds("actor");
        let mut frames = Vec::new();
        if let Some((low, high)) = bounds.filter(|_| whole) {
            // For the arms and the steps.
            let air = Vec3::new(0.0, (high.y - low.y) * 0.06, 0.0);
            for time in actor.times() {
                preview.hold_clip("actor", time);
                let things = preview.scene(None);
                let scene = Scene {
                    meshes: things.meshes,
                    poses: things.poses,
                    ..on_the_floor(low, high + air)
                };
                frames.push(self.capture(&scene, &actor.clip)?);
            }
        }
        // One that is wrong is read again.
        if whole {
            self.actor = Some((file, stamp, preview));
        }
        Some(frames)
    }

    /// At rest.
    fn model(&mut self, file: &Path) -> Option<Scene> {
        let model = load_gltf(file).ok()?;
        let (low, high) = model.bounds()?;
        let meshes = upload_model(&model, &self.gpu, &mut self.renderer).ok()?;
        Some(Scene {
            meshes,
            poses: rest_poses(&model),
            ..on_the_floor(low, high)
        })
    }

    /// Through its own camera.
    fn scene(&mut self, project: &Project, file: &Path) -> Option<(Scene, bool)> {
        let document = Document::open(file).ok()?;
        project.check_references(&document).ok()?;
        self.loaded(Preview::new(&document), file)
    }

    /// The whole image, as large as fits, as a 2D scene shows it.
    fn image(&mut self, file: &Path) -> Option<(Scene, bool)> {
        let (width, height) = flat::png_size(file)?;
        let wide = width as f32 / height as f32;
        let name = file.file_name()?.to_str()?;
        // Small ones are pixel art, which stays sharp.
        let pixel = width.max(height) <= 96;
        // A little air around it.
        let tall = (wide * SIZE.1 as f32 / SIZE.0 as f32).max(1.0) * 1.1;
        let text = format!(
            "(version: 1, entities: [\
             (id: \"camera\", components: [Transform(), \
             Camera2d(height: {tall}, background: (0.008, 0.009, 0.012))]), \
             (id: \"image\", components: [Transform(), \
             Sprite(image: {name:?}, width: {wide}, height: 1.0, pixel: {pixel})])])"
        );
        // In memory only, beside the image for its path to hold.
        let beside = file.with_file_name("image.ron");
        let document = Document::from_text(&text, &beside).ok()?;
        self.loaded(Preview::new(&document), file)
    }

    fn loaded(&mut self, mut preview: Preview, file: &Path) -> Option<(Scene, bool)> {
        while preview.load(&self.gpu, &mut self.renderer).ok()? {
            thread::sleep(Duration::from_millis(1));
        }
        // Without it, the sky lights the scene.
        let light = preview.reload_light(&self.gpu, &mut self.renderer);
        if let Err(error) = light {
            tracing::debug!("{}: {error}", file.display());
        }
        let whole = preview.model_errors().is_empty()
            && preview.clip_errors().is_empty()
            && preview.image_errors().is_empty()
            && preview.material_errors().is_empty();
        Some((preview.scene(None), whole))
    }
}

/// A box on a plain floor, under a soft light, without what is in it.
fn on_the_floor(low: Vec3, high: Vec3) -> Scene {
    let radius = (low.distance(high) * 0.5).max(1e-3);
    let center = (low + high) * 0.5;
    let color = Vec3::new(0.026, 0.03, 0.036);
    let floor = Object {
        shape: Shape::Plane,
        transform: Mat4::from_translation(center.with_y(low.y - radius * 0.002))
            * Mat4::from_scale(Vec3::splat(radius * 80.0)),
        material: Material {
            color,
            roughness: 0.9,
            ..Material::default()
        },
        key: 0,
        sight: Default::default(),
    };
    Scene {
        camera: around(low, high),
        sun: Sun {
            direction: Vec3::new(0.35, -1.0, -0.75),
            color: Vec3::new(6.4, 6.0, 5.6),
            shadow_distance: radius * 10.0,
        },
        sky: Sky {
            zenith: Vec3::splat(0.75),
            horizon: Vec3::new(0.42, 0.46, 0.52),
            ground: Vec3::splat(0.2),
        },
        objects: vec![floor],
        haze_distance: f32::INFINITY,
        ..Scene::default()
    }
}

/// Sees all of a box, a little from above and from the front.
fn around(low: Vec3, high: Vec3) -> Camera {
    let center = (low + high) * 0.5;
    let from = Vec3::new(0.62, 0.42, 0.85).normalize();
    let camera = Camera {
        fov_y: 26_f32.to_radians(),
        position: center + from,
        ..Camera::default()
    }
    .look_at(center);
    let up = camera.right().cross(camera.forward());
    let tall = (camera.fov_y * 0.5).tan();
    let wide = tall * SIZE.0 as f32 / SIZE.1 as f32;
    // As near as every corner allows.
    let distance = (0..8)
        .map(|corner| {
            let pick = |bit: i32, low: f32, high: f32| {
                if corner & bit == 0 { low } else { high }
            };
            let corner = Vec3::new(
                pick(1, low.x, high.x),
                pick(2, low.y, high.y),
                pick(4, low.z, high.z),
            ) - center;
            let side = corner.dot(camera.right()).abs() / wide;
            let above = corner.dot(up).abs() / tall;
            corner.dot(from) + side.max(above)
        })
        .fold(1e-3, f32::max)
        * 1.12;
    Camera {
        position: center + from * distance,
        near: (distance * 0.01).max(1e-4),
        ..camera
    }
}

/// The folder for the pictures of this user.
pub fn user_cache() -> Option<PathBuf> {
    let folder = |name| std::env::var_os(name).filter(|path| !path.is_empty());
    let folder = if cfg!(windows) {
        PathBuf::from(folder("LOCALAPPDATA")?)
    } else {
        match folder("XDG_CACHE_HOME") {
            Some(own) => PathBuf::from(own),
            None => Path::new(&folder("HOME")?).join(".cache"),
        }
    };
    Some(folder.join("Quilha/thumbnails"))
}

/// The name has all that the picture depends on.
fn place(cache: &Path, job: &Job, needs: &[Need]) -> PathBuf {
    let file = fs::canonicalize(&job.file).unwrap_or_else(|_| job.file.clone());
    let mut hasher = DefaultHasher::new();
    (LOOKS, SIZE, file, job.stamp).hash(&mut hasher);
    let folder = job.file.parent().unwrap_or(Path::new(""));
    for (file, stamp) in needs {
        // The same wherever the editor was started from.
        (file.strip_prefix(folder).unwrap_or(file), stamp).hash(&mut hasher);
    }
    cache.join(format!("{:016x}.bin", hasher.finish()))
}

fn sum(pixels: &[u8]) -> [u8; 8] {
    let mut hasher = DefaultHasher::new();
    pixels.hash(&mut hasher);
    hasher.finish().to_le_bytes()
}

/// `None` if it is not there or is not whole: then it is drawn again.
fn read(path: &Path) -> Option<RgbaImage> {
    let whole = MAGIC.len() + 8 + (SIZE.0 * SIZE.1 * 4) as usize;
    let mut bytes = Vec::with_capacity(whole + 1);
    let file = File::open(path).ok()?;
    file.take(whole as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() != whole {
        return None;
    }
    let (head, pixels) = bytes.split_at(MAGIC.len() + 8);
    let (magic, check) = head.split_at(MAGIC.len());
    if magic != MAGIC || check != sum(pixels) {
        return None;
    }
    // `prune` drops the ones that were not used for longer. Without the right to
    // write there, nothing is dropped either.
    let used = File::options().write(true).open(path);
    let _ = used.and_then(|file| file.set_modified(SystemTime::now()));
    RgbaImage::from_raw(SIZE.0, SIZE.1, pixels.to_vec())
}

fn write(path: &Path, image: &RgbaImage) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let bytes = [MAGIC.as_slice(), &sum(image), image].concat();
    // Another editor may be reading it.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    fs::write(&part, bytes)?;
    fs::rename(&part, path)
}

/// Drops the ones that were not used for longer when there are too many.
fn prune(cache: &Path) {
    let Ok(files) = fs::read_dir(cache) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = files
        .flatten()
        .filter(|file| {
            let path = file.path();
            path.extension()
                .is_some_and(|end| end == "bin" || end == "part")
        })
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    if files.len() <= MOST_KEPT {
        return;
    }
    files.sort();
    for (_, file) in &files[..files.len() - MOST_KEPT] {
        // Another editor may have done it.
        let _ = fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_picture_comes_from_the_cache() {
        let name = format!("quilha-thumbnails-{}", std::process::id());
        let cache = std::env::temp_dir().join(name);
        let path = cache.join("a.bin");
        assert!(read(&path).is_none(), "nothing there");
        let image = RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| [x as u8, y as u8, 7, 255].into());
        write(&path, &image).unwrap();
        assert_eq!(read(&path), Some(image));

        let good = fs::read(&path).unwrap();
        let mut bent = good.clone();
        bent[5000] ^= 1;
        let long = [good.as_slice(), b"more"].concat();
        for bad in [
            &[] as &[u8],
            b"QUILHAT1",
            &good[..good.len() - 1],
            &bent,
            &long,
        ] {
            fs::write(&path, bad).unwrap();
            assert!(read(&path).is_none(), "{} bytes", bad.len());
        }
        fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn a_changed_file_has_another_place_in_the_cache() {
        let job = |bytes, seconds| Job {
            asset: Asset {
                path: "a.glb".to_owned(),
                kind: AssetKind::Model,
                bytes,
            },
            file: "a.glb".into(),
            stamp: (
                bytes,
                Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)),
            ),
        };
        let at = |job: &Job| place(Path::new("cache"), job, &[]);
        assert_eq!(at(&job(1, 2)), at(&job(1, 2)));
        assert_ne!(at(&job(1, 2)), at(&job(3, 2)));
        assert_ne!(at(&job(1, 2)), at(&job(1, 4)));

        let with = |stamp| place(Path::new("cache"), &job(1, 2), &[("a.bin".into(), stamp)]);
        assert_ne!(with(None), with(Some((1, None))));
        assert_ne!(with(Some((2, None))), with(Some((1, None))));
    }

    #[test]
    fn the_whole_box_is_in_the_picture_and_fills_it() {
        for (low, high) in [
            (Vec3::splat(-1.0), Vec3::ONE),
            (Vec3::new(-20.0, 0.0, -0.1), Vec3::new(20.0, 0.2, 0.1)),
            (Vec3::new(3.0, 0.0, 5.0), Vec3::new(3.1, 9.0, 5.1)),
        ] {
            let camera = around(low, high);
            let matrix = camera.view_projection(SIZE.0 as f32 / SIZE.1 as f32);
            let mut most = 0.0_f32;
            for corner in 0..8 {
                let pick = |bit: i32| if corner & bit == 0 { 0.0 } else { 1.0 };
                let part = Vec3::new(pick(1), pick(2), pick(4));
                let at = matrix.project_point3(low + (high - low) * part);
                most = most.max(at.x.abs()).max(at.y.abs());
            }
            assert!((0.7..1.0).contains(&most), "{low} {high}: {most}");
        }
    }

    /// A project with an empty model, which is never drawn: the thread is one that
    /// the test ends.
    fn made(name: &str) -> (PathBuf, Project, Asset) {
        let name = format!("quilha-thumbnails-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("a.glb"), "").unwrap();
        let project = Project::open(&folder).unwrap();
        let asset = Asset {
            path: "a.glb".to_owned(),
            kind: AssetKind::Model,
            bytes: 0,
        };
        (folder, project, asset)
    }

    #[test]
    fn a_picture_is_asked_for_again_once_when_the_thread_ends() {
        let (folder, project, asset) = made("ended");
        let ctx = Context::default();
        let mut thumbnails = Thumbnails::on(None);
        // Never asks a real thread.
        thumbnails.begin(&ctx, &project, true);
        thumbnails.get(&asset);
        thumbnails.end();
        for again in [true, false] {
            let stamp = thumbnails.known["a.glb"].stamp;
            thumbnails.current = Some(("a.glb".to_owned(), stamp));
            thumbnails.worker = Some(Worker {
                jobs: channel().0,
                done: channel().1,
            });
            thumbnails.begin(&ctx, &project, true);
            thumbnails.get(&asset);
            assert_eq!(thumbnails.next.is_some(), again);
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pictures_out_of_sight_are_let_go() {
        let (folder, project, asset) = made("sight");
        let ctx = Context::default();
        let mut thumbnails = Thumbnails::on(None);
        let mut at = |time: f64, seen: std::ops::Range<usize>| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let mut shown = ctx.run_ui(input, |_| {
                thumbnails.begin(&ctx, &project, true);
                for index in seen.clone() {
                    let path = format!("{index}.glb");
                    let asset = Asset {
                        path: path.clone(),
                        ..asset.clone()
                    };
                    thumbnails.get(&asset);
                    let image = ColorImage::filled([1, 1], egui::Color32::RED);
                    let texture = ctx.load_texture(&path, image, TextureOptions::LINEAR);
                    thumbnails.known.get_mut(&path).unwrap().texture = Some(texture);
                }
                thumbnails.end();
            });
            shown.textures_delta.clear();
            let first = thumbnails.known.contains_key("0.glb");
            (thumbnails.known.len(), first)
        };
        assert_eq!(at(10.0, 0..150), (150, true));
        assert_eq!(at(20.0, 100..260), (MOST_HELD, false), "the oldest go");
        assert_eq!(at(30.0, 0..300), (300, true), "all in sight stay");
        assert_eq!(at(31.0 + KEEP, 5..7), (2, false), "long out of sight");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_cache_drops_what_was_not_used_for_longer() {
        let name = format!("quilha-thumbnails-prune-{}", std::process::id());
        let cache = std::env::temp_dir().join(name);
        fs::create_dir_all(&cache).unwrap();
        let day = Duration::from_secs(86_400);
        let old = SystemTime::now() - 3 * day;
        let put = |name: String, time| {
            let path = cache.join(name);
            fs::write(&path, "").unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(time).unwrap();
            path
        };
        for index in 1..MOST_KEPT {
            put(format!("{index}.bin"), old + day);
        }
        let forgotten = put("forgotten.bin".to_owned(), old + day / 2);
        // The first one to be made, but it is in use.
        let used = cache.join("used.bin");
        write(&used, &RgbaImage::new(SIZE.0, SIZE.1)).unwrap();
        let file = File::options().write(true).open(&used).unwrap();
        file.set_modified(old).unwrap();
        drop(file);
        assert!(read(&used).is_some());
        prune(&cache);
        assert!(used.exists() && !forgotten.exists());
        fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn a_picture_with_a_model_missing_is_not_kept() {
        let (folder, project, _) = made("missing");
        let model = "(id: \"a\", name: \"A\", components: [Transform(), Model(path: \"b.glb\")])";
        let text = format!("(version: 1, entities: [{model}])");
        let file = folder.join("a.ron");
        fs::write(&file, &text).unwrap();
        let cache = folder.join("cache");
        let job = || Job {
            asset: Asset {
                path: "a.ron".to_owned(),
                kind: AssetKind::Scene,
                bytes: text.len() as u64,
            },
            file: file.clone(),
            stamp: stamp_of(&file).unwrap(),
        };
        let kept = || fs::read_dir(&cache).map_or(0, Iterator::count);
        let draw = || {
            let worker = start(Some(project.clone()), Some(cache.clone())).unwrap();
            worker.jobs.send(Ask::File(job())).unwrap();
            worker.done.recv().unwrap()
        };
        if Gpu::headless().is_err() && std::env::var_os("QUILHA_REQUIRE_GPU").is_none() {
            return;
        }
        let done = draw();
        assert!(done.image.is_some());
        let names = |done: &Done| -> Vec<(PathBuf, bool)> {
            let needs = done.needs.iter();
            needs
                .map(|(file, stamp)| (file.clone(), stamp.is_some()))
                .collect()
        };
        let (light, model) = (folder.join("a.light"), folder.join("b.glb"));
        let expected = [(light.clone(), false), (model.clone(), false)];
        assert_eq!(names(&done), expected);
        assert_eq!(kept(), 0);

        let boat = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
        fs::copy(boat, &model).unwrap();
        assert_eq!(names(&draw()), [(light, false), (model, true)]);
        assert_eq!(kept(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_model_refers_to_is_needed_too() {
        let (folder, project, _) = made("refers");
        let gltf = r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"b.bin","byteLength":4}]}"#;
        fs::write(folder.join("b.gltf"), gltf).unwrap();
        let model = |path: &str| {
            format!("(id: \"a\", name: \"A\", components: [Transform(), Model(path: \"{path}\")])")
        };
        let needed = |path: &str| {
            let file = folder.join("a.ron");
            fs::write(&file, format!("(version: 1, entities: [{}])", model(path))).unwrap();
            let job = Job {
                asset: Asset {
                    path: "a.ron".to_owned(),
                    kind: AssetKind::Scene,
                    bytes: 0,
                },
                stamp: stamp_of(&file).unwrap(),
                file,
            };
            let needs = needs(&project, &job).into_iter();
            needs.map(|(file, _)| file).collect::<Vec<_>>()
        };
        let all = ["a.light", "b.gltf", "b.bin"].map(|name| folder.join(name));
        assert_eq!(needed("b.gltf"), all);
        assert!(needed("../b.gltf").is_empty(), "outside of the project");
        fs::remove_dir_all(&folder).unwrap();
    }
}
