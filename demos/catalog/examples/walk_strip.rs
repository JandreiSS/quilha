//! Plays a scene of a character with a script, puts some pictures side by side and
//! tells how much its feet slide:
//!
//! `cargo run --release -p demo-catalog --example walk_strip -- scene.ron input.ron 320x360 6 out/walk.png 60 90 120`
//!
//! The numbers at the end are the steps to picture, in rows of 6. The feet are
//! what the scene has in pure red, green, blue and yellow: small spheres held with
//! `Attach` to `LeftFoot`, `RightFoot`, `LeftToes` and `RightToes`.

use std::error::Error;
use std::path::Path;

use quilha_engine::glam::Vec3;
use quilha_engine::render::{Gpu, OffscreenTarget, Renderer, RgbaImage, View};
use quilha_engine::scene::Document;
use quilha_engine::{App, InputScript};

const DT: f32 = 1.0 / 60.0;
/// As in the header.
const FEET: [Vec3; 4] = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(1.0, 1.0, 0.0)];
/// Meters above its lowest place where a foot is still on the ground.
const TOUCH: f32 = 0.015;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scene, script, size, columns, out, steps @ ..] = arguments.as_slice() else {
        return Err("usage: walk_strip SCENE INPUT WIDTHxHEIGHT COLUMNS OUT.png STEP...".into());
    };
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 320x360")?;
    let (width, height): (u32, u32) = (width.parse()?, height.parse()?);
    let columns: u32 = columns.parse()?;
    let steps: Vec<usize> = steps
        .iter()
        .map(|step| step.parse())
        .collect::<Result<_, _>>()?;
    let count = u32::try_from(steps.len())?;
    if columns == 0 || count == 0 {
        return Err("ask for at least 1 picture and 1 column".into());
    }

    let script = InputScript::from_ron(&std::fs::read_to_string(script)?, Path::new(script))?;
    let mut game = demo_catalog::open_game(&Document::open(Path::new(scene))?)?;
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width, height)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    game.load(&gpu, &mut renderer)?;
    let mut strip = RgbaImage::new(width * columns, height * count.div_ceil(columns));
    let mut track = Vec::new();
    for (step, input) in script.inputs().enumerate() {
        game.update(&input, DT);
        track.push(feet(game.view()));
        for (picture, _) in steps.iter().enumerate().filter(|(_, at)| **at == step) {
            let image = target.capture(&gpu, &mut renderer, game.view())?;
            let picture = u32::try_from(picture)?;
            let (left, top) = (picture % columns * width, picture / columns * height);
            for (x, y, pixel) in image.enumerate_pixels() {
                strip.put_pixel(left + x, top + y, *pixel);
            }
        }
    }
    if let Some(folder) = Path::new(out).parent() {
        std::fs::create_dir_all(folder)?;
    }
    strip.save(out)?;

    println!("from step  m/s   slide of the foot on the ground");
    // Half a second each, to tell the changes from the steady walk.
    for (part, seconds) in track.chunks(30).enumerate() {
        // Each clip has its lowest place, so only what is close counts.
        let around = (part * 30).saturating_sub(15)..(part * 30 + 45).min(track.len());
        tell(part * 30, seconds, &track[around]);
    }
    Ok(())
}

fn feet(view: View<'_>) -> Option<[Vec3; 4]> {
    let View::Scene(scene) = view else {
        return None;
    };
    let mut feet = [None; 4];
    for object in &scene.objects {
        if let Some(at) = FEET
            .iter()
            .position(|color| *color == object.material.color)
        {
            feet[at] = Some(object.transform.w_axis.truncate());
        }
    }
    let [Some(a), Some(b), Some(c), Some(d)] = feet else {
        return None;
    };
    Some([a, b, c, d])
}

/// How far what touches the ground moves on it.
fn tell(first: usize, part: &[Option<[Vec3; 4]>], around: &[Option<[Vec3; 4]>]) {
    let lowest: [f32; 4] = std::array::from_fn(|foot| {
        let heights = around.iter().flatten().map(|feet| feet[foot].y);
        heights.fold(f32::MAX, f32::min)
    });
    let (mut slid, mut steps, mut way) = (0.0, 0, 0.0);
    for pair in part.windows(2) {
        let [Some(before), Some(now)] = pair else {
            return println!("{first:9}  no feet in the scene");
        };
        let level = |foot: usize| (now[foot] - before[foot]).with_y(0.0).length();
        // The middle of the feet goes as the body does.
        let middle = |feet: &[Vec3; 4]| (feet[0] + feet[1]).with_y(0.0) / 2.0;
        way += middle(now).distance(middle(before));
        // The one most on the ground: a heel first, then toes.
        let above = |foot: usize| now[foot].y.max(before[foot].y) - lowest[foot];
        let on = (0..4).min_by(|a, b| above(*a).total_cmp(&above(*b)));
        if let Some(on) = on.filter(|on| above(*on) < TOUCH) {
            slid += level(on);
            steps += 1;
        }
    }
    let seconds = part.len().saturating_sub(1).max(1) as f32 * DT;
    if steps == 0 {
        return println!("{first:9}  {:4.2}  in the air", way / seconds);
    }
    println!(
        "{first:9}  {:4.2}  {:5.2} cm/s ({:4.1}% of the speed, {steps} steps touching)",
        way / seconds,
        slid * 100.0 / (steps as f32 * DT),
        slid / (steps as f32 * DT) / (way / seconds).max(1e-3) * 100.0,
    );
}
