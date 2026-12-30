//! Plays a script and saves some of its frames as a window would show them. For
//! looking for trails and flicker without opening a window:
//!
//! `cargo run --release -p demo-workshop --example film -- demos/workshop/scripts/tour.ron 200 20 1280x720 out/film`
//!
//! saves the 20 frames after step 200. `still.png` is a capture of the last,
//! which it should look like. Two more arguments are the lighting, `baked` or
//! `traced`, and the resolution, which `still.png` does not follow: it is always
//! `native`. A script that changes them in the menu, as `light.ron`, is followed.

use std::error::Error;
use std::path::Path;

use quilha_engine::render::{Gpu, OffscreenTarget, Renderer, Resolution};
use quilha_engine::scene::Document;
use quilha_engine::{App, InputScript, follow_choices};

const DT: f32 = 1.0 / 60.0;
/// Frames drawn and not saved, for what builds up over time.
const WARMUP: usize = 30;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [script, skip, frames, size, folder, rest @ ..] = arguments.as_slice() else {
        return Err(
            "usage: film SCRIPT.ron SKIP FRAMES WIDTHxHEIGHT FOLDER [LIGHTING [RESOLUTION [UPSCALER]]]".into(),
        );
    };
    let (skip, frames): (usize, usize) = (skip.parse()?, frames.parse()?);
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 1280x720")?;
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;

    let script = InputScript::from_ron(&std::fs::read_to_string(script)?, Path::new(script))?;
    let mut game = demo_workshop::open(&Document::open(Path::new(demo_workshop::SCENE))?)?;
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
    game.load(&gpu, &mut renderer)?;

    for (step, input) in script.inputs().take(skip + frames).enumerate() {
        game.update(&input, DT);
        // The script may choose others in the menu.
        follow_choices(&game, &mut renderer);
        if step + WARMUP < skip {
            continue;
        }
        let image = target.frame(&gpu, &mut renderer, game.view())?;
        if step >= skip {
            image.save(folder.join(format!("{:04}.png", step + 1)))?;
        }
    }
    renderer.set_resolution(Resolution::Native);
    let image = target.capture(&gpu, &mut renderer, game.view())?;
    image.save(folder.join("still.png"))?;
    Ok(())
}
