//! Plays a script and saves some of its frames as a window would show them. For
//! looking at movement without opening a window:
//!
//! `cargo run --release -p demo-grove --example film -- demos/grove/scripts/walk.ron 200 20 1280x720 out/film`
//!
//! saves 20 frames after step 200. A last argument saves one in every so many
//! steps. For each one it writes the step and where the walker and the camera
//! are, in meters, to cut the picture around the walker.

use std::error::Error;
use std::path::Path;

use quilha_engine::render::{Gpu, OffscreenTarget, Renderer};
use quilha_engine::scene::Document;
use quilha_engine::{App, InputScript};

const DT: f32 = 1.0 / 60.0;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [script, skip, frames, size, folder, every @ ..] = arguments.as_slice() else {
        return Err("usage: film SCRIPT.ron SKIP FRAMES WIDTHxHEIGHT FOLDER [EVERY]".into());
    };
    let (skip, frames): (usize, usize) = (skip.parse()?, frames.parse()?);
    let every: usize = every.first().map_or(Ok(1), |every| every.parse())?;
    if every == 0 {
        return Err("EVERY must be at least 1: it is the steps from a frame to the next".into());
    }
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 1280x720")?;
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;

    let script = InputScript::from_ron(&std::fs::read_to_string(script)?, Path::new(script))?;
    let mut game = demo_grove::open(&Document::open(Path::new(demo_grove::SCENE))?)?;
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width.parse()?, height.parse()?)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    game.load(&gpu, &mut renderer)?;

    for (step, input) in script.inputs().take(skip + frames * every).enumerate() {
        game.update(&input, DT);
        if step >= skip && (step - skip).is_multiple_of(every) {
            let image = target.frame(&gpu, &mut renderer, game.view())?;
            image.save(folder.join(format!("{:04}.png", step + 1)))?;
            let report = game.report();
            let walker = report.walker2d.map_or([0.0; 2], |walker| walker.position);
            let camera = report.entities.iter().find(|entity| entity.id == "camera");
            let camera = camera.map_or([0.0; 3], |camera| camera.position);
            let ([x, y], [left, up, _]) = (walker, camera);
            println!("{} {x} {y} {left} {up}", step + 1);
        }
    }
    Ok(())
}
