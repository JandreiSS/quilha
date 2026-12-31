//! Prints how long each recipe takes to make, in milliseconds: the median of some
//! runs, for each size.

use std::time::Instant;

use quilha_assets::recipe::{Recipe, RecipeError, RecipeKind};

fn main() -> Result<(), RecipeError> {
    for pixels in [256, 512, 1024, 2048] {
        for kind in RecipeKind::ALL {
            let recipe = Recipe {
                pixels,
                ..Recipe::new(kind)
            };
            let mut times = Vec::new();
            for _ in 0..5 {
                let start = Instant::now();
                std::hint::black_box(recipe.paint()?);
                times.push(start.elapsed().as_secs_f32() * 1000.0);
            }
            times.sort_by(f32::total_cmp);
            println!(
                "{pixels:>4} {:<6} {:>8.1} ms",
                format!("{kind:?}"),
                times[2]
            );
        }
    }
    Ok(())
}
