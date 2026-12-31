//! Measures the CPU time of characters that play a clip, without a window:
//!
//! `cargo run --release -p quilha-engine --example many_poses -- hero.glb walk.clip 100`
//!
//! The update moves the clocks, works out the poses and collects what to draw.
//! It is measured again with all of them at rest. Nothing is drawn: the GPU only
//! receives the model.

use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use quilha_core::FIXED_DT;
use quilha_engine::render::{Gpu, OffscreenTarget, Renderer};
use quilha_engine::scene::{Document, SceneApp};
use quilha_engine::{App, Input};

const WARM_UP: usize = 30;
const FRAMES: usize = 1000;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [model, clips, count] = arguments.as_slice() else {
        return Err("usage: many_poses MODEL.glb CLIPS.clip CHARACTERS".into());
    };
    let count: usize = count.parse()?;
    let gpu = Gpu::headless()?;
    println!("{count} characters\ncpu ms         median     p95");
    // The scene is only in memory, and its paths start where this runs.
    for (name, clips) in [("playing", Some(clips.as_str())), ("at rest", None)] {
        let document = scene(model, clips, count)?;
        let mut app = SceneApp::from_document("Poses", &document);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        app.load(&gpu, &mut renderer)?;
        let mut updates = Vec::new();
        for frame in 0..WARM_UP + FRAMES {
            let start = Instant::now();
            app.update(&Input::default(), FIXED_DT);
            let update = start.elapsed();
            if frame >= WARM_UP {
                updates.push(update);
            }
        }
        let [median, p95] = summary(updates);
        println!("{name:12} {median:>8.3} {p95:>7.3}");
    }
    Ok(())
}

/// The median and what 95% of the frames stay below, in milliseconds.
fn summary(mut times: Vec<Duration>) -> [f64; 2] {
    times.sort();
    [50, 95].map(|percent| times[(times.len() - 1) * percent / 100].as_secs_f64() * 1e3)
}

/// In rows of 10. Each has its own speed, for them not to be at the same moment.
fn scene(model: &str, clips: Option<&str>, count: usize) -> Result<Document, Box<dyn Error>> {
    let mut text = "(version: 1, entities: [(id: \"camera\", components: \
                    [Transform(position: (0.0, 6.0, 14.0), rotation: (-20.0, 0.0, 0.0)), \
                    Camera()]),"
        .to_owned();
    for index in 0..count {
        let (x, z) = (index % 10, index / 10);
        let (x, z) = (x as f32 * 1.2 - 5.4, z as f32 * -1.2);
        let speed = 0.8 + index as f32 * 0.0037;
        let animation = clips.map_or_else(String::new, |clips| {
            format!(", Animation(file: {clips:?}, speed: {speed:?})")
        });
        write!(
            text,
            "(id: \"c{index}\", components: [Transform(position: ({x:?}, 0.0, {z:?})), \
             Model(path: {model:?}){animation}]),"
        )?;
    }
    text.push_str("])");
    Ok(Document::from_text(&text, Path::new("poses.ron"))?)
}
