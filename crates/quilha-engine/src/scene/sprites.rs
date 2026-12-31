//! The images of a 2D scene: read, sent to the GPU and turned into what to draw.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{With, Without};
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use quilha_assets::{RgbaImage, load_image};
use quilha_render::{self as render, Gpu, RenderError, Renderer, SpriteImageId, SpriteSheet};

use super::models::wrong_case;
use super::pick::{Ray, hit_square};
use super::world::walk;
use super::{ComponentData, Document, Problem, SceneError, Sprite, SpriteAnimation};
use crate::EngineError;

/// The most frames of an image, as the renderer keeps one layer for each.
const MAX_FRAMES: u64 = 256;
/// A pixel fainter than this is clicked through: 10% of 255, rounded up.
const SOLID_ALPHA: u8 = 26;
/// The most that the images of one scene may take on the GPU.
pub(crate) const IMAGE_BUDGET: u64 = 1 << 30;

/// What tells one image on the GPU from another: a path and its grid.
pub(crate) type ImageKey = (String, SpriteSheet);

/// Images on the GPU, by the path of the sprites that show them and then by
/// their grid. In two steps, so that looking one up copies no path.
pub type SpriteImages = HashMap<String, HashMap<SpriteSheet, SpriteImageId>>;

pub(crate) fn sheet_of(sprite: &Sprite) -> SpriteSheet {
    SpriteSheet {
        columns: sprite.columns as u32,
        rows: sprite.rows as u32,
        pixel: sprite.pixel,
    }
}

/// The images that the sprites of `world` show, those of one file together.
pub(crate) fn wanted_images(world: &mut World) -> BTreeSet<ImageKey> {
    let mut query = world.query::<&Sprite>();
    let mut wanted = BTreeSet::new();
    for sprite in query.iter(world) {
        wanted.insert((sprite.image.clone(), sheet_of(sprite)));
    }
    wanted
}

/// What an image of this size takes on the GPU, with its mipmaps.
pub(crate) fn gpu_bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4 * 4 / 3
}

/// Why images that take `total` bytes on the GPU do not fit in `budget`.
pub(crate) fn budget_problem(total: u64, budget: u64) -> Option<String> {
    let mib = |bytes: u64| bytes.div_ceil(1 << 20);
    (total > budget).then(|| {
        format!(
            "with it, the images of the sprites take {} MiB on the GPU, more than {}. Use \
             smaller images, or the same columns, rows and pixel in the sprites that share one",
            mib(total),
            mib(budget)
        )
    })
}

/// Reads each file that the sprites of `world` show once and sends all its grids
/// to the GPU before reading the next, so that only one is in memory. Paths are
/// relative to `folder`. What does not load, does not fit its grid or passes
/// `budget` is told in the log and left out; only a lost GPU is an error.
pub(crate) fn load_sprite_images(
    world: &mut World,
    folder: &Path,
    budget: u64,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<SpriteImages, EngineError> {
    let mut sent = SpriteImages::new();
    let mut used = 0;
    let mut read: Option<(String, Option<RgbaImage>)> = None;
    for (path, sheet) in wanted_images(world) {
        if read.as_ref().is_none_or(|(last, _)| *last != path) {
            // The one before is dropped first.
            drop(read.take());
            let image = load_image(&folder.join(&path))
                .map_err(|error| tracing::warn!("a sprite is not drawn: {error}"));
            read = Some((path.clone(), image.ok()));
        }
        let Some((_, Some(image))) = &read else {
            continue;
        };
        let total = used + gpu_bytes(image.width(), image.height());
        if let Some(problem) = budget_problem(total, budget) {
            tracing::error!("a sprite of {path:?} is not drawn: {problem}");
            continue;
        }
        match renderer.add_sprite_image(gpu, image, sheet) {
            Ok(id) => {
                used = total;
                sent.entry(path).or_default().insert(sheet, id);
            }
            Err(error @ RenderError::DeviceLost(_)) => return Err(error.into()),
            Err(error) => tracing::warn!("a sprite of {path:?} is not drawn: {error}"),
        }
    }
    Ok(sent)
}

/// The clock of a [`SpriteAnimation`], in whole steps.
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct SpriteClock {
    /// Of the animation that started the clock: with others it starts again.
    first: f32,
    count: f32,
    steps: u64,
}

impl SpriteClock {
    fn start(animation: &SpriteAnimation) -> Self {
        Self {
            first: animation.first,
            count: animation.count,
            steps: 0,
        }
    }

    fn is_of(&self, animation: &SpriteAnimation) -> bool {
        (self.first, self.count) == (animation.first, animation.count)
    }
}

/// Advances every `SpriteAnimation` by one fixed step.
pub(crate) fn advance_sprites(world: &mut World) {
    let mut stopped =
        world.query_filtered::<Entity, (With<SpriteClock>, Without<SpriteAnimation>)>();
    let stopped: Vec<Entity> = stopped.iter(world).collect();
    for entity in stopped {
        world.entity_mut(entity).remove::<SpriteClock>();
    }
    let mut new = world.query_filtered::<(Entity, &SpriteAnimation), Without<SpriteClock>>();
    let new: Vec<_> = new
        .iter(world)
        .map(|(entity, animation)| (entity, SpriteClock::start(animation)))
        .collect();
    for (entity, clock) in new {
        world.entity_mut(entity).insert(clock);
    }
    let mut clocks = world.query::<(&SpriteAnimation, &mut SpriteClock)>();
    for (animation, mut clock) in clocks.iter_mut(world) {
        if !clock.is_of(animation) {
            *clock = SpriteClock::start(animation);
        }
        clock.steps += 1;
    }
}

/// The frame after `steps` steps of an animation.
fn animation_frame(animation: &SpriteAnimation, steps: u64) -> u32 {
    let count = u64::from((animation.count as u32).max(1));
    // In `f64`, so that whole rates change frames on the exact step.
    let played = steps as f64 * f64::from(animation.fps) / 60.0;
    let played = played as u64;
    let index = if animation.repeat {
        played % count
    } else {
        played.min(count - 1)
    };
    (animation.first as u32).saturating_add(index as u32)
}

/// The frame that `entity` shows now: that of its animation, if it has one.
pub(crate) fn shown_frame(world: &World, entity: Entity, sprite: &Sprite) -> u32 {
    let animation = world.get::<SpriteAnimation>(entity);
    frame_of(sprite, animation, world.get::<SpriteClock>(entity))
}

fn frame_of(
    sprite: &Sprite,
    animation: Option<&SpriteAnimation>,
    clock: Option<&SpriteClock>,
) -> u32 {
    let Some(animation) = animation else {
        return sprite.frame as u32;
    };
    let clock = clock.filter(|clock| clock.is_of(animation));
    animation_frame(animation, clock.map_or(0, |clock| clock.steps))
}

/// The square of side 1 of a sprite, at its size.
fn square(sprite: &Sprite, matrix: Mat4) -> Mat4 {
    Mat4::from_cols(
        matrix.x_axis * sprite.width,
        matrix.y_axis * sprite.height,
        matrix.z_axis,
        matrix.w_axis,
    )
}

/// What of an entity makes its picture.
type Shown = (
    &'static Sprite,
    Option<&'static SpriteAnimation>,
    Option<&'static SpriteClock>,
);

/// What the renderer draws for the sprites of `world`, in the order of the
/// hierarchy, which decides between equal `layer` and `order`. One whose image
/// is not in `images` is not drawn. `alpha` as in [`extract`](super::extract).
pub fn extract_sprites(
    world: &mut World,
    images: &SpriteImages,
    alpha: f32,
) -> Vec<render::Sprite> {
    if world.query::<&Sprite>().iter(world).next().is_none() {
        return Vec::new();
    }
    let placed = walk(world, alpha);
    extract_or_tell(world, images, &placed, |_| {})
}

/// [`extract_sprites`] with the walk of `world` already made, giving `missed`
/// each sprite without its image.
pub(super) fn extract_or_tell(
    world: &mut World,
    images: &SpriteImages,
    placed: &[(Entity, Mat4)],
    mut missed: impl FnMut(&Sprite),
) -> Vec<render::Sprite> {
    // All of an entity is looked up once, which matters with thousands.
    // Not `try_query`, which finds nothing where no entity was ever animated.
    let sprites = world.query::<Shown>();
    let world = &*world;
    let mut drawn = Vec::with_capacity(placed.len());
    drawn.extend(placed.iter().filter_map(|&(entity, matrix)| {
        let (sprite, animation, clock) = sprites.get_manual(world, entity).ok()?;
        let sheets = images.get(sprite.image.as_str());
        let Some(&image) = sheets.and_then(|sheets| sheets.get(&sheet_of(sprite))) else {
            missed(sprite);
            return None;
        };
        Some(render::Sprite {
            image,
            transform: square(sprite, matrix),
            frame: frame_of(sprite, animation, clock),
            flip_x: sprite.flip_x,
            color: Vec3::from_array(sprite.color),
            opacity: sprite.opacity,
            glow: sprite.glow,
            layer: sprite.layer,
            order: sprite.order,
        })
    }));
    drawn
}

/// Why an image of `width` by `height` pixels cannot be cut as `sheet`.
fn grid_problem(width: u32, height: u32, sheet: SpriteSheet) -> Option<String> {
    let SpriteSheet { columns, rows, .. } = sheet;
    let frames = u64::from(columns) * u64::from(rows);
    if frames > MAX_FRAMES {
        return Some(format!(
            "{columns} columns and {rows} rows make {frames} frames, more than {MAX_FRAMES}. \
             Split the image in two"
        ));
    }
    let divides = |side: u32, parts: u32| parts != 0 && side.is_multiple_of(parts);
    if divides(width, columns) && divides(height, rows) {
        return None;
    }
    Some(format!(
        "the image is {width}x{height} pixels, which do not divide into {columns} columns and \
         {rows} rows. Change columns and rows, or the size of the image"
    ))
}

/// Every image that is missing, broken or does not fit its grid. Needs no GPU.
pub fn check_sprites(document: &Document) -> Vec<SceneError> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    // The size of each image, read once.
    let mut read: HashMap<&str, Result<(u32, u32), String>> = HashMap::new();
    let mut errors = Vec::new();
    // Each pair of file and grid is on the GPU once.
    let mut counted = BTreeSet::new();
    let mut used = 0;
    for entity in document.entities() {
        for data in &entity.components {
            let ComponentData::Sprite(sprite) = data else {
                continue;
            };
            let file = folder.join(&sprite.image);
            let size = read.entry(&sprite.image).or_insert_with(|| {
                let image = load_image(&file).map_err(|error| error.to_string())?;
                wrong_case(&file).map_or_else(|| Ok(image.dimensions()), Err)
            });
            let message = match size {
                Err(message) => message.clone(),
                Ok((width, height)) => match grid_problem(*width, *height, sheet_of(sprite)) {
                    Some(problem) => format!("{}: {problem}", file.display()),
                    None => {
                        if !counted.insert((sprite.image.as_str(), sheet_of(sprite))) {
                            continue;
                        }
                        let total = used + gpu_bytes(*width, *height);
                        match budget_problem(total, IMAGE_BUDGET) {
                            Some(problem) => format!("{}: {problem}", file.display()),
                            None => {
                                used = total;
                                continue;
                            }
                        }
                    }
                },
            };
            errors.push(SceneError {
                file: document.path().map(Path::to_owned),
                entity: Some(entity.id.clone()),
                ..Problem::BadImage(message).into()
            });
        }
    }
    errors
}

/// Which pixels of an image can be clicked.
pub(crate) struct Mask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

impl Mask {
    pub fn of(image: &RgbaImage) -> Self {
        Self {
            width: image.width(),
            height: image.height(),
            alpha: image.pixels().map(|pixel| pixel[3]).collect(),
        }
    }
}

/// By the path of the image.
pub(crate) type Masks = HashMap<String, Mask>;

/// The sprite that is drawn on top where a ray crosses, and how many meters
/// away. `placed` has the entities in the order of the hierarchy. Where a pixel
/// is transparent, the one behind is hit, and one whose image is not in `masks`
/// is not drawn.
pub(crate) fn pick_sprite(
    world: &World,
    placed: impl IntoIterator<Item = (Entity, Mat4)>,
    masks: &Masks,
    ray: &Ray,
) -> Option<(Entity, f32)> {
    let mut top: Option<(&Sprite, Entity, f64)> = None;
    for (entity, matrix) in placed {
        let Some(sprite) = world.get::<Sprite>(entity) else {
            continue;
        };
        // Behind what was found, it does not need to be looked at. As the
        // renderer sorts, -0 is 0.
        let behind = top.is_some_and(|(top, ..)| {
            let layers = (sprite.layer + 0.0).total_cmp(&(top.layer + 0.0));
            let orders = (sprite.order + 0.0).total_cmp(&(top.order + 0.0));
            layers.then(orders).is_lt()
        });
        let Some(mask) = masks.get(&sprite.image) else {
            continue;
        };
        let sheet = sheet_of(sprite);
        if behind || sprite.opacity <= 0.0 || grid_problem(mask.width, mask.height, sheet).is_some()
        {
            continue;
        }
        let frame = shown_frame(world, entity, sprite);
        if u64::from(frame) >= u64::from(sheet.columns) * u64::from(sheet.rows) {
            continue;
        }
        let Some((distance, point)) = hit_square(ray, square(sprite, matrix)) else {
            continue;
        };
        let u = if sprite.flip_x { -point.x } else { point.x } + 0.5;
        let (width, height) = (mask.width / sheet.columns, mask.height / sheet.rows);
        let texel = |at: f64, size: u32| ((at * f64::from(size)) as u32).min(size - 1);
        let x = frame % sheet.columns * width + texel(u, width);
        let y = frame / sheet.columns * height + texel(0.5 - point.y, height);
        if mask.alpha[y as usize * mask.width as usize + x as usize] >= SOLID_ALPHA {
            top = Some((sprite, entity, distance));
        }
    }
    top.map(|(_, entity, distance)| (entity, distance as f32))
}

#[cfg(test)]
mod tests {

    use std::time::{Duration, Instant};

    use quilha_core::FIXED_DT;
    use quilha_render::{OffscreenTarget, View};

    use super::*;
    use crate::animation::tests::{Folder, gpu};
    use crate::scene::Materials;
    use crate::scene::world::tests::{placed, record};
    use crate::scene::{
        Camera2d, EntityRecord, Models, Motion, Preview, SceneApp, Transform, extract, spawn,
    };
    use crate::{App, Input};

    fn animation(first: f32, count: f32, repeat: bool) -> SpriteAnimation {
        SpriteAnimation {
            first,
            count,
            fps: 12.0,
            repeat,
        }
    }

    /// An entity that shows frame 7 unless it is animated.
    fn animated(animation: Option<SpriteAnimation>) -> (World, Entity) {
        let mut world = World::new();
        let sprite = Sprite {
            columns: 8.0,
            frame: 7.0,
            ..Default::default()
        };
        let mut entity = world.spawn(sprite);
        if let Some(animation) = animation {
            entity.insert(animation);
        }
        let entity = entity.id();
        (world, entity)
    }

    fn frame(world: &World, entity: Entity) -> u32 {
        shown_frame(world, entity, world.get::<Sprite>(entity).unwrap())
    }

    /// The frames before the first step and after each of `steps`.
    fn frames(animation: SpriteAnimation, steps: usize) -> Vec<u32> {
        let (mut world, entity) = animated(Some(animation));
        let mut seen = vec![frame(&world, entity)];
        for _ in 0..steps {
            advance_sprites(&mut world);
            seen.push(frame(&world, entity));
        }
        seen
    }

    #[test]
    fn an_animation_changes_frames_on_the_exact_step() {
        // At 12 frames a second, one lasts 5 steps.
        let seen = frames(animation(2.0, 3.0, true), 16);
        let at = |step: usize| seen[step];
        assert_eq!(
            [at(0), at(4), at(5), at(9), at(10), at(14)],
            [2, 2, 3, 3, 4, 4]
        );
        // Back to the first.
        assert_eq!([at(15), at(16)], [2, 2]);
        assert_eq!(seen, frames(animation(2.0, 3.0, true), 16));
        let once = frames(animation(2.0, 3.0, false), 100);
        assert_eq!([once[10], once[15], once[100]], [4, 4, 4]);
        let stopped = SpriteAnimation {
            fps: 0.0,
            ..animation(2.0, 3.0, true)
        };
        assert_eq!(frames(stopped, 30)[30], 2);
        let (mut still, entity) = animated(None);
        advance_sprites(&mut still);
        assert_eq!(frame(&still, entity), 7);
    }

    #[test]
    fn other_frames_start_the_animation_again() {
        let (mut world, entity) = animated(Some(animation(0.0, 4.0, true)));
        let steps = |world: &mut World, count| (0..count).for_each(|_| advance_sprites(world));
        steps(&mut world, 7);
        assert_eq!(frame(&world, entity), 1);
        // The same frames at another rate go on.
        world.get_mut::<SpriteAnimation>(entity).unwrap().fps = 30.0;
        assert_eq!(frame(&world, entity), 3);
        for (first, count) in [(4.0, 4.0), (4.0, 3.0)] {
            steps(&mut world, 7);
            let mut changed = world.get_mut::<SpriteAnimation>(entity).unwrap();
            (changed.first, changed.count, changed.fps) = (first, count, 12.0);
            // Already before the next step.
            assert_eq!(frame(&world, entity), 4);
            steps(&mut world, 4);
            assert_eq!(frame(&world, entity), 4);
            steps(&mut world, 1);
            assert_eq!(frame(&world, entity), 5);
        }
        // Taken away and put back.
        world.entity_mut(entity).remove::<SpriteAnimation>();
        steps(&mut world, 1);
        assert!(world.get::<SpriteClock>(entity).is_none());
    }

    fn picture(folder: &Folder, name: &str, width: u32, height: u32) {
        let image = RgbaImage::from_fn(width, height, |_, _| [255; 4].into());
        image.save(folder.0.join(name)).unwrap();
    }

    #[test]
    fn check_tells_why_each_image_cannot_be_shown() {
        let folder = Folder::new("check-sprites");
        picture(&folder, "Ball.png", 8, 4);
        std::fs::write(folder.0.join("broken.png"), "not a picture").unwrap();
        let entity =
            |id: &str, fields: &str| format!("(id: \"{id}\", components: [Sprite({fields})]),");
        let check = |entities: String| check_sprites(&folder.scene(&entities));
        let good = entity("good", "image: \"Ball.png\", columns: 4, rows: 2");
        assert_eq!(check(good.clone()), []);
        let cases = [
            (
                "missing",
                "image: \"gone.png\"",
                "Check that the file exists",
            ),
            ("broken", "image: \"broken.png\"", "Save it again"),
            ("uneven", "image: \"Ball.png\", columns: 3", "do not divide"),
            ("tall", "image: \"Ball.png\", rows: 8", "do not divide"),
            (
                "many",
                "image: \"Ball.png\", columns: 256, rows: 2",
                "more than 256",
            ),
        ];
        for (id, fields, expected) in cases {
            let errors = check(good.clone() + &entity(id, fields));
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_eq!(errors[0].entity.as_deref(), Some(id));
            let message = errors[0].to_string();
            assert!(message.contains(expected), "{message}");
            assert!(message.contains(".png"), "{message}");
        }
        // Only where the system finds it anyway does the case need telling.
        let errors = check(entity("case", "image: \"ball.png\""));
        let message = errors[0].to_string();
        if folder.0.join("ball.png").exists() {
            assert!(message.contains("\"Ball.png\""), "{message}");
            assert!(message.contains("Linux"), "{message}");
        }
    }

    /// 4x2 pixels in 2 columns: the first frame is solid on its left half, the
    /// second one is all solid.
    fn half() -> Masks {
        let image = RgbaImage::from_fn(4, 2, |x, _| {
            let alpha = [255, 25, 26, 255][x as usize];
            [255, 255, 255, alpha].into()
        });
        Masks::from([("half.png".to_owned(), Mask::of(&image))])
    }

    fn sprite(layer: f32, order: f32) -> Sprite {
        Sprite {
            image: "half.png".to_owned(),
            columns: 2.0,
            width: 2.0,
            layer,
            order,
            ..Default::default()
        }
    }

    /// Which of `sprites`, all at the origin, is clicked at `x`.
    fn clicked(sprites: &[Sprite], x: f32) -> Option<usize> {
        let mut world = World::new();
        let spawned: Vec<Entity> = sprites
            .iter()
            .map(|sprite| world.spawn(sprite.clone()).id())
            .collect();
        let placed = spawned.iter().map(|&entity| (entity, Mat4::IDENTITY));
        let ray = Ray {
            origin: Vec3::new(x, 0.0, 10.0),
            direction: Vec3::NEG_Z,
        };
        let (hit, distance) = pick_sprite(&world, placed, &half(), &ray)?;
        assert!((distance - 10.0).abs() < 1e-4);
        spawned.iter().position(|&entity| entity == hit)
    }

    #[test]
    fn a_click_goes_through_transparent_pixels() {
        let back = Sprite {
            frame: 1.0,
            ..sprite(0.0, 0.0)
        };
        let front = sprite(1.0, 0.0);
        let both = [front.clone(), back.clone()];
        assert_eq!(clicked(&both, -0.5), Some(0));
        assert_eq!(clicked(&both, 0.5), Some(1));
        assert_eq!(clicked(std::slice::from_ref(&front), 0.5), None);
        assert_eq!(clicked(&both, 1.5), None);
        // Mirrored, the solid half is on the right.
        let mirrored = Sprite {
            flip_x: true,
            ..front.clone()
        };
        assert_eq!(clicked(&[mirrored.clone(), back.clone()], 0.5), Some(0));
        assert_eq!(clicked(&[mirrored, back.clone()], -0.5), Some(1));
        // What is not drawn is not hit.
        for hidden in [
            Sprite {
                opacity: 0.0,
                ..front.clone()
            },
            Sprite {
                frame: 2.0,
                ..front.clone()
            },
            Sprite {
                image: "gone.png".to_owned(),
                ..front.clone()
            },
            Sprite {
                columns: 3.0,
                ..front.clone()
            },
        ] {
            assert_eq!(clicked(&[hidden, back.clone()], -0.5), Some(1));
        }
    }

    #[test]
    fn a_click_takes_the_sprite_drawn_on_top() {
        let solid = |layer, order| Sprite {
            frame: 1.0,
            ..sprite(layer, order)
        };
        // The layer before the order, and the later one when all is equal.
        assert_eq!(clicked(&[solid(1.0, 0.0), solid(0.0, 9.0)], 0.0), Some(0));
        assert_eq!(clicked(&[solid(0.0, 1.0), solid(0.0, 0.0)], 0.0), Some(0));
        assert_eq!(clicked(&[solid(0.0, 0.0), solid(0.0, 0.0)], 0.0), Some(1));
        // As the renderer draws them, -0 is not behind 0.
        assert_eq!(clicked(&[solid(0.0, 0.0), solid(-0.0, -0.0)], 0.0), Some(1));
    }

    fn scene_2d(entities: &[EntityRecord]) -> (World, render::Scene) {
        let mut world = World::new();
        spawn(&mut world, entities);
        let scene = extract(&mut world, &Models::new(), &Materials::default(), 1.0);
        (world, scene)
    }

    #[test]
    fn a_2d_camera_looks_straight_at_the_plane_and_moves_between_steps() {
        let lens = Camera2d {
            height: 6.0,
            background: [0.1, 0.2, 0.3],
        };
        let (mut world, scene) = scene_2d(&[record(
            "eye",
            None,
            vec![
                placed([3.0, 2.0, 7.0], [0.0; 3]),
                ComponentData::Camera2d(lens),
            ],
        )]);
        assert_eq!(scene.backdrop, Some(Vec3::new(0.1, 0.2, 0.3)));
        let camera = scene.camera;
        assert_eq!(camera.position.truncate(), glam::Vec2::new(3.0, 2.0));
        assert_eq!(camera.forward(), Vec3::NEG_Z);
        let render::Projection::Orthographic { height, .. } = camera.projection else {
            panic!("{:?}", camera.projection);
        };
        assert_eq!(height, 6.0);
        // What is at the camera's X and Y is in the middle of the picture.
        let middle = camera
            .view_projection(2.0)
            .project_point3(Vec3::new(3.0, 2.0, 0.0));
        assert!(middle.truncate().length() < 1e-5, "{middle}");

        let mut query = world.query_filtered::<Entity, With<Camera2d>>();
        let eye = query.single(&world).unwrap();
        let before = Transform {
            position: [1.0, 2.0, 0.0],
            ..Default::default()
        };
        world.entity_mut(eye).insert(Motion { before });
        let between = extract(&mut world, &Models::new(), &Materials::default(), 0.5)
            .camera
            .position;
        assert_eq!(between.x, 2.0);
    }

    #[test]
    fn a_3d_scene_has_no_backdrop() {
        let (_, scene) = scene_2d(&[record("eye", None, vec![placed([0.0; 3], [0.0; 3])])]);
        assert_eq!(scene.backdrop, None);
        assert_eq!(scene.camera.projection, render::Projection::Perspective);
    }

    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const ORANGE: [u8; 4] = [200, 100, 50, 255];
    const RED: [u8; 4] = [180, 20, 30, 255];
    const GREEN: [u8; 4] = [30, 160, 40, 255];

    /// A scene seen at 16 pixels a meter in a picture of 64: a hero that blinks
    /// in the middle, over a square that shows around it.
    fn small_scene(folder: &Folder) -> Document {
        let save = |name: &str, width, colors: [[u8; 4]; 2]| {
            let image = RgbaImage::from_fn(width, 4, |x, _| colors[(x / 4) as usize % 2].into());
            image.save(folder.0.join(name)).unwrap();
        };
        save("hero.png", 8, [RED, GREEN]);
        save("square.png", 4, [ORANGE, ORANGE]);
        folder.scene(
            r#"(id: "eye", components: [
                Transform(position: (5.0, 3.0, 0.0)),
                Camera2d(height: 4.0, background: (0.0, 0.0, 1.0)),
            ]),
            (id: "hero", components: [
                Transform(position: (5.0, 3.0, 0.0)),
                Sprite(image: "hero.png", columns: 2, layer: 1.0),
                SpriteAnimation(count: 2, fps: 60.0),
            ]),
            (id: "square", components: [
                Transform(position: (5.0, 3.0, 0.0)),
                Sprite(image: "square.png", width: 2.0, height: 2.0),
            ]),"#,
        )
    }

    /// The colors at the middle, on the square around the hero, and outside.
    fn colors(picture: &RgbaImage) -> [[u8; 4]; 3] {
        [32, 44, 4].map(|x| picture.get_pixel(x, 32).0)
    }

    #[test]
    fn a_2d_scene_is_drawn_with_the_colors_of_its_images() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("sprite-picture");
        let document = small_scene(&folder);
        let mut app = SceneApp::from_document("Test", &document);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let target = OffscreenTarget::new(&gpu, 64, 64).unwrap();
        app.load(&gpu, &mut renderer).unwrap();
        let mut shoot = |app: &SceneApp| target.capture(&gpu, &mut renderer, app.view()).unwrap();
        assert_eq!(colors(&shoot(&app)), [RED, ORANGE, BLUE]);
        app.update(&Input::default(), FIXED_DT);
        assert_eq!(colors(&shoot(&app)), [GREEN, ORANGE, BLUE]);
        // To an image that the scene already had.
        let hero = app.entity("hero").unwrap();
        let mut sprite = app.world_mut().get_mut::<Sprite>(hero).unwrap();
        (sprite.image, sprite.columns) = ("square.png".to_owned(), 1.0);
        app.world_mut().entity_mut(hero).remove::<SpriteAnimation>();
        app.update(&Input::default(), FIXED_DT);
        assert_eq!(colors(&shoot(&app)), [ORANGE, ORANGE, BLUE]);
    }

    #[test]
    fn images_past_the_budget_are_left_out() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("sprite-budget");
        let document = small_scene(&folder);
        let mut world = World::new();
        spawn(&mut world, document.entities());
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        // Room for the 8x4 of the hero and not for the 4x4 of the square too.
        let budget = gpu_bytes(8, 4);
        let sent = load_sprite_images(&mut world, &folder.0, budget, &gpu, &mut renderer);
        let sent: Vec<String> = sent.unwrap().into_keys().collect();
        assert_eq!(sent, ["hero.png"]);
        assert_eq!(budget_problem(budget, budget), None);
        let problem = budget_problem(3 << 20, 1 << 20).unwrap();
        assert!(
            problem.contains("3 MiB") && problem.contains("Use smaller"),
            "{problem}"
        );
    }

    #[test]
    fn a_scene_without_animations_is_drawn() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("sprite-still");
        picture(&folder, "ball.png", 4, 4);
        let mut world = World::new();
        world.spawn(Sprite {
            image: "ball.png".to_owned(),
            ..Default::default()
        });
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let budget = IMAGE_BUDGET;
        let images = load_sprite_images(&mut world, &folder.0, budget, &gpu, &mut renderer);
        assert_eq!(extract_sprites(&mut world, &images.unwrap(), 1.0).len(), 1);
    }

    #[test]
    fn a_preview_loads_images_as_they_change_and_picks_them() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("sprite-preview");
        let document = small_scene(&folder);
        let mut preview = Preview::new(&document);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let target = OffscreenTarget::new(&gpu, 64, 64).unwrap();
        let load = |preview: &mut Preview, renderer: &mut Renderer| {
            let start = Instant::now();
            while preview.load(&gpu, renderer).unwrap() {
                assert!(start.elapsed() < Duration::from_secs(60), "never ends");
                std::thread::yield_now();
            }
        };
        load(&mut preview, &mut renderer);
        let shoot = |preview: &mut Preview, renderer: &mut Renderer| {
            let scene = preview.scene(None);
            colors(&target.capture(&gpu, renderer, View::Scene(&scene)).unwrap())
        };
        assert_eq!(shoot(&mut preview, &mut renderer), [RED, ORANGE, BLUE]);

        // Another grid, as while its number is dragged, and back, as by undo.
        let first = preview.scene(None);
        let other = Sprite {
            image: "hero.png".to_owned(),
            layer: 1.0,
            ..Default::default()
        };
        preview.show("hero", ComponentData::Sprite(other));
        load(&mut preview, &mut renderer);
        let old = target.capture(&gpu, &mut renderer, View::Scene(&first));
        // What no sprite shows was freed: only the square is left of it.
        assert_eq!(colors(&old.unwrap()), [ORANGE, ORANGE, BLUE]);
        preview.restore("hero");
        load(&mut preview, &mut renderer);
        assert_eq!(shoot(&mut preview, &mut renderer), [RED, ORANGE, BLUE]);

        let click = |preview: &Preview, x: f32| {
            let ray = Ray {
                origin: Vec3::new(x, 3.0, 50.0),
                direction: Vec3::NEG_Z,
            };
            preview.pick(ray).map(|(id, _)| id)
        };
        assert_eq!(click(&preview, 5.0).as_deref(), Some("hero"));
        assert_eq!(click(&preview, 5.8).as_deref(), Some("square"));
        assert_eq!(click(&preview, 6.5), None);
        let bounds = preview.bounds("square").unwrap();
        assert_eq!(
            bounds,
            (Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.0))
        );

        // A grid that does not fit, then an image that was not loaded yet.
        let broken = Sprite {
            image: "hero.png".to_owned(),
            columns: 3.0,
            ..Default::default()
        };
        preview.show("square", ComponentData::Sprite(broken));
        load(&mut preview, &mut renderer);
        assert!(preview.image_errors()["hero.png"].contains("hero.png"));
        assert_eq!(shoot(&mut preview, &mut renderer), [RED, BLUE, BLUE]);
        let gone = Sprite {
            image: "gone.png".to_owned(),
            ..Default::default()
        };
        preview.show("square", ComponentData::Sprite(gone));
        load(&mut preview, &mut renderer);
        assert!(preview.image_errors()["gone.png"].contains("Check that the file exists"));
        // What is not shown anymore is not wrong.
        preview.restore("square");
        load(&mut preview, &mut renderer);
        assert!(preview.image_errors().is_empty());
        assert_eq!(shoot(&mut preview, &mut renderer), [RED, ORANGE, BLUE]);
    }
}
