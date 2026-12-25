//! Writes the models of `scenes/workshop.ron` to `assets`. Everything is
//! computed here, so they have no third-party content:
//!
//! `cargo run -p demo-workshop --example make_workshop`
//!
//! Run it without `--release`, to get the same bytes again.

use std::error::Error;
use std::path::Path;

#[path = "../../../model/examples/glb/mod.rs"]
mod glb;

mod figure;
mod furniture;
mod materials;
mod shell;
mod things;

use glb::{Glb, Surface};

/// Surfaces and their materials.
type Parts = Vec<(usize, Surface)>;
type Build = fn(&mut Glb) -> Result<Parts, Box<dyn Error>>;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    std::fs::create_dir_all(&folder)?;
    let models: [(&str, Build); 12] = [
        ("shell", shell::shell),
        ("platform", shell::platform),
        ("details", shell::details),
        ("window", shell::window),
        ("door", shell::door),
        ("bench", furniture::bench),
        ("shelf", furniture::shelf),
        ("lamp", furniture::lamp),
        ("crate", things::wooden_crate),
        ("ball", things::ball),
        ("can", things::can),
        ("toolbox", things::toolbox),
    ];
    let save = |name: &str, bytes: Vec<u8>| -> Result<(), Box<dyn Error>> {
        let path = folder.join(format!("{name}.glb"));
        std::fs::write(&path, &bytes)?;
        println!("{} ({} KB)", path.display(), bytes.len() / 1024);
        Ok(())
    };
    for (name, build) in models {
        let mut glb = Glb::default();
        let parts = build(&mut glb)?;
        let mesh = glb.mesh(name, &parts);
        let nodes = serde_json::json!([{ "name": name, "mesh": mesh }]);
        save(name, glb.finish("Quilha make_workshop", nodes)?)?;
    }
    save("figure", figure::write()?)
}
