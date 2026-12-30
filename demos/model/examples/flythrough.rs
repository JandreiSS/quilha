//! Moves the camera of a scene file to the side while it turns, the same step
//! every frame, and saves each frame as a window would show it. For looking for
//! trails, flicker and blur without opening a window:
//!
//! `cargo run --release -p demo-model --example flythrough -- scene.ron 60 1280x720 out/fly`
//!
//! `still.png` is a capture from where the camera ends, which the last frame
//! should look like. Two more arguments are the lighting, `baked` or `traced`, and
//! the resolution, which `still.png` does not follow: it is always `native`.

use std::error::Error;
use std::path::Path;

use quilha_engine::render::{Gpu, OffscreenTarget, Renderer, Resolution, Scene, View};
use quilha_engine::scene::{Document, SceneApp};
use quilha_engine::{App, Input};

/// Of a video at 60 frames per second.
const DT: f32 = 1.0 / 60.0;
/// Meters and radians per second.
const SPEED: f32 = 0.6;
const TURN: f32 = 0.06;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scene, frames, size, folder, rest @ ..] = arguments.as_slice() else {
        return Err(
            "usage: flythrough SCENE.ron FRAMES WIDTHxHEIGHT FOLDER [LIGHTING [RESOLUTION [UPSCALER]]]".into(),
        );
    };
    let frames: u32 = frames.parse()?;
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 1280x720")?;
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;

    let mut app = SceneApp::from_document("Flythrough", &Document::open(Path::new(scene))?);
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width.parse()?, height.parse()?)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    if let Some(lighting) = rest.first() {
        renderer.set_lighting(lighting.parse()?);
    }
    if let Some(resolution) = rest.get(1) {
        renderer.set_resolution(resolution.parse()?);
    }
    if let Some(upscaler) = rest.get(2) {
        renderer.set_upscaler(upscaler.parse()?);
    }
    app.load(&gpu, &mut renderer)?;

    for frame in 0..frames {
        app.update(&Input::default(), DT);
        let scene = moved(&app, frame as f32 * DT)?;
        let image = target.frame(&gpu, &mut renderer, View::Scene(&scene))?;
        image.save(folder.join(format!("{frame:04}.png")))?;
        if frame + 1 == frames {
            renderer.set_resolution(Resolution::Native);
            let image = target.capture(&gpu, &mut renderer, View::Scene(&scene))?;
            image.save(folder.join("still.png"))?;
        }
    }
    Ok(())
}

/// What `app` shows, with the camera where it is after `time` seconds.
fn moved(app: &SceneApp, time: f32) -> Result<Scene, Box<dyn Error>> {
    let View::Scene(scene) = app.view() else {
        return Err("only scenes can be flown through".into());
    };
    let mut scene = scene.clone();
    scene.camera.position += scene.camera.right() * SPEED * time;
    scene.camera.yaw += TURN * time;
    Ok(scene)
}
