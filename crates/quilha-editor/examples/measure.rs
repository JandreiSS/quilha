//! How long the editor takes per frame, without a window:
//! `cargo run --release -p quilha-editor --example measure -- [scene] [--size 2560x1440]`
//!
//! `interface` is the CPU time of the panels and their triangles. `frame` is all of
//! it, one after the other: the interface, the edits, the picture of the scene and
//! the wait for the GPU.

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use clap::Parser;
use egui::{Event, Key, Modifiers, PointerButton, Vec2, vec2};
use quilha_editor::Harness;
use quilha_engine::render::OffscreenTarget;
use quilha_engine::scene::ComponentKind;

type Outcome<T> = Result<T, Box<dyn Error>>;

const NONE: Modifiers = Modifiers::NONE;
/// Not counted, at the start of each part.
const WARM_UP: usize = 30;

#[derive(Parser)]
struct Options {
    /// From the folder of the project.
    #[arg(default_value = "demos/workshop/scenes/workshop.ron")]
    scene: String,
    #[arg(long, default_value = ".")]
    project: String,
    #[arg(long, default_value = "2560x1440", value_parser = size)]
    size: (u32, u32),
    /// Of each part.
    #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u32).range(1..))]
    frames: u32,
}

fn size(text: &str) -> Result<(u32, u32), String> {
    let parse = |text: &str| text.parse().ok().filter(|side| (320..=8192).contains(side));
    text.split_once('x')
        .and_then(|(width, height)| Some((parse(width)?, parse(height)?)))
        .ok_or_else(|| "use WIDTHxHEIGHT, from 320 to 8192, such as 2560x1440".to_owned())
}

struct Bench {
    editor: Harness,
    target: OffscreenTarget,
    frames: usize,
}

impl Bench {
    /// Measures frames, each with the events that `events` gives for its number.
    fn part(&mut self, name: &str, mut events: impl FnMut(usize) -> Vec<Event>) -> Outcome<()> {
        let mut interface = Vec::new();
        let mut whole = Vec::new();
        let pictures = self.editor.bench().pictures();
        for index in 0..WARM_UP + self.frames {
            let events = events(index);
            let start = Instant::now();
            self.editor.frame(events)?;
            self.editor.paint(&self.target)?;
            let device = self.editor.gpu().device();
            device.poll(wgpu::PollType::wait_indefinitely())?;
            if index >= WARM_UP {
                whole.push(start.elapsed().as_secs_f64() * 1e3);
                let time = self.editor.bench().interface_time();
                interface.push(time.as_secs_f64() * 1e3);
            }
        }
        let drawn = self.editor.bench().pictures() - pictures;
        println!(
            "{name:<22}{}{}{:>9}",
            numbers(interface),
            numbers(whole),
            format!("{}%", drawn * 100 / (WARM_UP + self.frames) as u64)
        );
        Ok(())
    }
}

/// Median, 95th percentile and longest.
fn numbers(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part).round() as usize];
    format!("{:>9.2}{:>8.2}{:>8.2}", at(0.5), at(0.95), at(1.0))
}

/// Back and forth, a little in every frame.
fn sway(index: usize, reach: f32) -> f32 {
    (index as f32 * 0.05).sin() * reach
}

fn main() -> Outcome<()> {
    let options = Options::parse();
    let mut editor = Harness::open(
        Path::new(&options.project),
        Some(&options.scene),
        options.size,
    )?;
    editor.settle()?;
    let records = editor.editor().document().entities();
    let solid = records.iter().find(|record| {
        let has = |kind| record.component(kind).is_some();
        has(ComponentKind::Body) && has(ComponentKind::Transform)
    });
    let Some(entity) = solid.or(records.first()).map(|record| record.id.clone()) else {
        let told = editor.editor().told();
        let scene = &options.scene;
        return Err(format!("{scene} has nothing to measure. {}", told.join("\n")).into());
    };
    let (width, height) = options.size;
    println!(
        "{} at {width}x{height}: {} entities, {} frames, on {}",
        options.scene,
        records.len(),
        options.frames,
        editor.gpu().info().name,
    );
    println!(
        "{:<22}{:>25}{:>25}{:>9}",
        "ms", "interface", "frame", "scene"
    );
    let heads = format!("{:>9}{:>8}{:>8}", "median", "p95", "max");
    println!("{:<22}{heads}{heads}{:>9}", "", "drawn");

    let target = OffscreenTarget::new(editor.gpu(), width, height)?;
    let mut bench = Bench {
        editor,
        target,
        frames: options.frames as usize,
    };
    // The first pictures of the files are made in these.
    bench.editor.dress()?;
    bench.part("pictures of files", |_| Vec::new())?;
    bench.part("still", |_| Vec::new())?;
    fly(&mut bench, "flying")?;

    bench.editor.click(&format!("hierarchy/{entity}"))?;
    bench.editor.press(Key::F, NONE)?;
    let from = bench.editor.find("viewport/handle/x")?.center();
    bench.editor.frame(vec![Event::PointerMoved(from)])?;
    bench.editor.button(from, PointerButton::Primary, true)?;
    bench.part("pulling a handle", |index| {
        let to = from + vec2(sway(index, 150.0), 0.0);
        vec![Event::PointerMoved(to)]
    })?;
    if bench.editor.editor().draft().is_none() {
        return Err("the handle was not pulled".into());
    }
    bench.editor.press(Key::Escape, NONE)?;
    bench.editor.button(from, PointerButton::Primary, false)?;

    bench.editor.click("inspector/Transform/position/x")?;
    bench.editor.write("0.")?;
    // Four digits, one per frame, and the same way back.
    bench.part("typing", |index| {
        if index % 8 < 4 {
            return vec![Event::Text("5".to_owned())];
        }
        [true, false]
            .map(|pressed| Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: NONE,
            })
            .to_vec()
    })?;
    if bench.editor.editor().draft().is_none() {
        return Err("nothing was typed".into());
    }
    bench.editor.press(Key::Escape, NONE)?;

    // From far enough to see all of them.
    bench.editor.click("tools/colliders")?;
    bench.editor.click("tools/colliders/all")?;
    bench.editor.press(Key::Escape, NONE)?;
    bench.editor.press(Key::F, NONE)?;
    bench.editor.settle()?;
    bench.part("colliders, still", |_| Vec::new())?;
    fly(&mut bench, "colliders, flying")
}

fn fly(bench: &mut Bench, name: &str) -> Outcome<()> {
    let center = bench.editor.find("viewport")?.center();
    bench.editor.frame(vec![Event::PointerMoved(center)])?;
    bench
        .editor
        .button(center, PointerButton::Secondary, true)?;
    if !bench.editor.is_looking() {
        return Err("the camera does not fly".into());
    }
    let mut last = 0.0;
    bench.part(name, |index| {
        let now = sway(index, 200.0);
        let moved = Vec2::new(now - last, 0.0);
        last = now;
        // To one side and back, or it would leave the scene behind.
        let key = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: NONE,
        };
        let right = index / 30 % 2 == 1;
        vec![
            Event::MouseMoved(moved),
            key(Key::A, !right),
            key(Key::D, right),
        ]
    })?;
    for held in [Key::A, Key::D] {
        bench.editor.key(held, NONE, false)?;
    }
    bench
        .editor
        .button(center, PointerButton::Secondary, false)?;
    Ok(())
}
