//! Paints the pictures of `scenes/grove.ron` into `assets`. Everything is
//! computed here, so they have no third-party content:
//!
//! `cargo run -p demo-grove --release --example make_grove`
//!
//! It gives the same bytes on every run. After `--`, the names of some pictures
//! paint only those.

use std::error::Error;
use std::path::Path;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};

mod ground;
mod paint;
mod sky;
mod things;
mod trees;
mod walker;

use demo_grove::poses;
use paint::Canvas;

type Picture = fn() -> Canvas;
/// Some paint more than one, such as the ground.
type Work = (&'static str, Box<dyn Fn() -> Vec<(String, Canvas)> + Send>);
/// The name of a file and what is in it.
type Painted = Result<(String, Vec<u8>), image::ImageError>;

const SMOOTH: [&str; 8] = [
    "sky",
    "mountains",
    "mist",
    "beams",
    "glow",
    "firefly",
    "rune-light",
    "swirl",
];

fn main() -> Result<(), Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&folder)?;
    let pictures: Vec<(&'static str, Picture)> = vec![
        ("sky", sky::sky),
        ("mountains", sky::mountains_far),
        ("hills", sky::hills),
        ("woods", trees::woods),
        ("undergrowth", trees::undergrowth),
        ("tree-1", || trees::tree(0, 1.0)),
        ("tree-2", || trees::tree(1, 1.0)),
        ("tree-3", || trees::tree(2, 1.0)),
        ("tree-4", || trees::tree(3, 1.0)),
        ("tree-5", || trees::tree(0, -1.0)),
        ("tree-6", || trees::tree(3, -1.0)),
        ("bush-1", || trees::bush(71, trees::GREEN)),
        ("bush-2", || trees::bush(73, trees::AMBER)),
        ("bush-3", || trees::bush(139, trees::OLIVE)),
        ("fern", || {
            trees::fern(79, &trees::Leaves::new(trees::GREEN), 160.0)
        }),
        ("thicket-1", || trees::thicket(83)),
        ("thicket-2", || trees::thicket(89)),
        ("bough", || trees::bough(97)),
        ("walker", || {
            sheet(poses::COLUMNS, poses::ROWS, walker::walker)
        }),
        ("scarf", walker::scarf_tails),
        ("crate-light", things::crate_light),
        ("crate-heavy", things::crate_heavy),
        ("ball", things::ball),
        ("log", things::log),
        ("boulder", things::boulder),
        ("board", things::board),
        ("trestle", things::trestle),
        ("lantern", || sheet(2, 1, things::lantern)),
        ("plate", || sheet(1, 2, things::plate)),
        ("gate", things::gate),
        ("gatehouse", things::gatehouse),
        ("rune-light", things::rune_light),
        ("portal", || sheet(2, 1, things::portal)),
        ("swirl", || sheet(6, 2, things::swirl)),
        ("mushrooms", things::mushrooms),
        ("stump", things::stump),
        ("rocks", things::rocks),
        ("step-rock", ground::step_rock),
        ("mist", sky::mist),
        ("beams", sky::beams),
        ("glow", sky::glow),
        ("firefly", || sheet(4, 2, sky::firefly)),
    ];
    let mut works: Vec<Work> = pictures
        .into_iter()
        .map(|(name, paint)| -> Work { (name, Box::new(move || vec![(name.into(), paint())])) })
        .collect();
    works.push(("ground", Box::new(ground::ground)));
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    works.retain(|(name, _)| wanted.is_empty() || wanted.iter().any(|one| one == name));
    let painted: Vec<Painted> = std::thread::scope(|scope| {
        let threads: Vec<_> = works
            .into_iter()
            .map(|(_, paint)| scope.spawn(move || paint().iter().map(encode).collect::<Vec<_>>()))
            .collect();
        let join = |thread: std::thread::ScopedJoinHandle<Vec<Painted>>| {
            thread.join().expect("a picture could not be painted")
        };
        threads.into_iter().flat_map(join).collect()
    });
    let mut total = 0;
    for picture in painted {
        let (name, bytes) = picture?;
        let path = folder.join(format!("{name}.png"));
        std::fs::write(&path, &bytes)?;
        println!("{} ({} KB)", path.display(), bytes.len() / 1024);
        total += bytes.len();
    }
    println!("{} KB in all", total / 1024);
    Ok(())
}

fn encode((name, canvas): &(String, Canvas)) -> Painted {
    // Smooth pictures would show the steps.
    let step = if SMOOTH.contains(&name.as_str()) {
        1
    } else {
        3
    };
    let mut bytes = Vec::new();
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            &canvas.bytes(step),
            canvas.width as u32,
            canvas.height as u32,
            ExtendedColorType::Rgba8,
        )?;
    Ok((name.clone(), bytes))
}

/// Frames side by side, from the top left, line by line.
fn sheet(columns: usize, rows: usize, frame: impl Fn(usize, usize) -> Canvas + Sync) -> Canvas {
    let count = columns * rows;
    let frames: Vec<Canvas> = std::thread::scope(|scope| {
        let frame = &frame;
        let threads: Vec<_> = (0..count)
            .map(|index| scope.spawn(move || frame(index, count)))
            .collect();
        let join = |thread: std::thread::ScopedJoinHandle<_>| {
            thread.join().expect("a frame could not be painted")
        };
        threads.into_iter().map(join).collect()
    });
    let (width, height) = (frames[0].width, frames[0].height);
    let mut all = Canvas {
        width: width * columns,
        height: height * rows,
        pixels: Vec::with_capacity(width * height * count),
        ..frames[0]
    };
    for line in frames.chunks(columns) {
        for y in 0..height {
            for frame in line {
                all.pixels
                    .extend_from_slice(&frame.pixels[y * width..][..width]);
            }
        }
    }
    all
}
