//! How the clips of a file walk, for choosing the speeds of a character:
//!
//! `cargo run --release -p quilha-assets --example gaits -- pack.clip`

use std::error::Error;
use std::path::Path;

use quilha_assets::{gait, load_clips};

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [file] = arguments.as_slice() else {
        return Err("usage: gaits FILE.clip".into());
    };
    let set = load_clips(Path::new(file))?;
    println!("clip                    m/s   stride  cycles  phase  seconds");
    for clip in &set.clips {
        if let Some(gait) = gait(clip, &set.nodes, &set.bones) {
            println!(
                "{:22} {:5.2}  {:5.2}   {:4}    {:5.2}  {:5.2}",
                clip.name, gait.speed, gait.stride, gait.cycles, gait.phase, clip.duration
            );
        }
    }
    Ok(())
}
