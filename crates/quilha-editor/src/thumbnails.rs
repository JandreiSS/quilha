//! Small pictures of the models and scenes in the list of files.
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
use quilha_engine::assets::load_gltf;
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{
    Camera, Gpu, Material, Object, OffscreenTarget, Renderer, RgbaImage, Scene, Shape, Sky, Sun,
    View,
};
use quilha_engine::scene::{Document, Preview};
use quilha_engine::{Asset, AssetKind, Project, rest_poses, upload_model};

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
const LOOKS: u32 = 2;
const MAGIC: &[u8; 8] = b"QUILHAT1";

/// What tells one version of a file from another.
type Stamp = (u64, Option<SystemTime>);

struct Job {
    asset: Asset,
    file: PathBuf,
    stamp: Stamp,
}

struct Known {
    /// Of the file, when it was last looked at.
    stamp: Stamp,
    looked: f64,
    /// Of the file that `texture` shows, or that cannot be drawn.
    done: Option<Stamp>,
    texture: Option<TextureHandle>,
}

struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Option<RgbaImage>>,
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
    /// The first one in sight without a picture.
    next: Option<Job>,
    /// The folder of the project of this frame.
    project: Option<Project>,
    busy: bool,
    /// A file was looked at in this frame. The disk is too slow for all at once.
    looked: bool,
    /// Others that were never looked at wait for their turn.
    more: bool,
    time: f64,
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
        (self.looked, self.more) = (false, false);
        self.time = ctx.input(|input| input.time);
        if self.project.is_none() {
            self.project = Some(project.clone());
            self.ctx = Some(ctx.clone());
        }
        self.receive(ctx);
    }

    fn receive(&mut self, ctx: &Context) {
        let (Some(worker), Some((path, _))) = (&self.worker, &self.current) else {
            return;
        };
        let image = match worker.done.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(image) => image,
            // It broke on this file. The next one has a new thread.
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                None
            }
        };
        let texture = image.map(|image| {
            let size = [image.width() as usize, image.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &image);
            ctx.load_texture(path, image, TextureOptions::LINEAR)
        });
        if let Some((path, stamp)) = self.current.take()
            && let Some(known) = self.known.get_mut(&path)
        {
            known.done = Some(stamp);
            // The last picture is better than none, as while a file is written.
            known.texture = texture.or(known.texture.take());
        }
    }

    /// The picture of a file in sight. `None` until there is one.
    pub fn get(&mut self, asset: &Asset) -> Option<TextureId> {
        let project = self.project.as_ref().filter(|_| self.on)?;
        if !self.known.contains_key(&asset.path) {
            let known = Known {
                stamp: (0, None),
                looked: f64::NEG_INFINITY,
                done: None,
                texture: None,
            };
            self.known.insert(asset.path.clone(), known);
        }
        let known = self.known.get_mut(&asset.path)?;
        let new = known.stamp.0 != asset.bytes || known.looked == f64::NEG_INFINITY;
        let old = new || self.time - known.looked > LOOK;
        // To look again is not worth waking the window for.
        self.more |= new && self.looked;
        let old = old && !self.looked;
        self.looked |= old;
        let wanted = known.done != Some(known.stamp);
        if (old || (wanted && self.next.is_none()))
            && let Ok(file) = project.existing(&asset.path)
        {
            if old {
                let modified = fs::metadata(&file).and_then(|data| data.modified()).ok();
                known.stamp = (asset.bytes, modified);
                known.looked = self.time;
            }
            if known.done != Some(known.stamp) && self.next.is_none() {
                self.next = Some(Job {
                    asset: asset.clone(),
                    file,
                    stamp: known.stamp,
                });
            }
        }
        known.texture.as_ref().map(TextureHandle::id)
    }

    /// Ends a frame: asks for a picture if none is on its way.
    pub fn end(&mut self) {
        if self.current.is_none()
            && !self.busy
            && let Some(job) = self.next.take()
        {
            let current = (job.asset.path.clone(), job.stamp);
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
            if sent.is_ok() {
                self.current = Some(current);
            } else {
                self.on = false;
            }
        }
        if (self.current.is_some() || self.more)
            && let Some(ctx) = &self.ctx
        {
            ctx.request_repaint_after(WAIT);
        }
    }

    /// Whether a picture is on its way.
    pub fn is_waiting(&self) -> bool {
        self.current.is_some() || self.next.is_some() || self.more
    }
}

fn start(project: Option<Project>, cache: Option<PathBuf>) -> Option<Worker> {
    let project = project?;
    let (jobs, asked) = channel::<Job>();
    let (told, done) = channel();
    let thread = thread::Builder::new().name("thumbnails".to_owned());
    let work = move || {
        if let Some(cache) = &cache {
            prune(cache);
        }
        let mut studio: Option<Studio> = None;
        while let Ok(job) = asked.recv_timeout(IDLE) {
            let kept = cache.as_ref().map(|cache| place(cache, &job));
            let mut image = kept.as_deref().and_then(read);
            if image.is_none() {
                if studio.as_ref().is_none_or(|it| it.drawn >= MOST_DRAWN) {
                    studio = Studio::new();
                }
                image = studio.as_mut().and_then(|it| it.draw(&project, &job));
                if let (Some(image), Some(path)) = (&image, &kept)
                    && let Err(error) = write(path, image)
                {
                    tracing::debug!("could not keep {}: {error}", path.display());
                }
            }
            if told.send(image).is_err() {
                return;
            }
        }
    };
    match thread.spawn(work) {
        Ok(_) => Some(Worker { jobs, done }),
        Err(error) => {
            tracing::warn!("could not start drawing the pictures of the files: {error}");
            None
        }
    }
}

/// Where the pictures are drawn, apart from the view.
struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    target: OffscreenTarget,
    drawn: u32,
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
            })
        };
        let made: Result<Self, quilha_engine::render::RenderError> = made();
        made.inspect_err(|error| tracing::warn!("no pictures of the files: {error}"))
            .ok()
    }

    fn draw(&mut self, project: &Project, job: &Job) -> Option<RgbaImage> {
        self.drawn += 1;
        let scene = match job.asset.kind {
            AssetKind::Model => self.model(&job.file)?,
            AssetKind::Scene => self.scene(project, &job.file)?,
            AssetKind::Script => return None,
        };
        let view = View::Scene(&scene);
        let drawn = self.target.capture(&self.gpu, &mut self.renderer, view);
        drawn
            .inspect_err(|error| tracing::debug!("{}: {error}", job.asset.path))
            .ok()
    }

    /// On a plain floor, under a soft light.
    fn model(&mut self, file: &Path) -> Option<Scene> {
        let model = load_gltf(file).ok()?;
        let (low, high) = model.bounds()?;
        let meshes = upload_model(&model, &self.gpu, &mut self.renderer).ok()?;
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
        };
        Some(Scene {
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
            meshes,
            poses: rest_poses(&model),
            haze_distance: f32::INFINITY,
            ..Scene::default()
        })
    }

    /// Through its own camera.
    fn scene(&mut self, project: &Project, file: &Path) -> Option<Scene> {
        let document = Document::open(file).ok()?;
        project.check_references(&document).ok()?;
        let mut preview = Preview::new(&document);
        while preview.load(&self.gpu, &mut self.renderer).ok()? {
            thread::sleep(Duration::from_millis(1));
        }
        // Without it, the sky lights the scene.
        let light = preview.reload_light(&self.gpu, &mut self.renderer);
        if let Err(error) = light {
            tracing::debug!("{}: {error}", file.display());
        }
        Some(preview.scene(None))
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
fn place(cache: &Path, job: &Job) -> PathBuf {
    let file = fs::canonicalize(&job.file).unwrap_or_else(|_| job.file.clone());
    let mut hasher = DefaultHasher::new();
    (LOOKS, SIZE, file, job.stamp).hash(&mut hasher);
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

/// Drops the oldest ones when there are too many.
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
        let at = |job: &Job| place(Path::new("cache"), job);
        assert_eq!(at(&job(1, 2)), at(&job(1, 2)));
        assert_ne!(at(&job(1, 2)), at(&job(3, 2)));
        assert_ne!(at(&job(1, 2)), at(&job(1, 4)));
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
}
