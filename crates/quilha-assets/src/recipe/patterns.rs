//! What each kind of recipe looks like at one place.

use super::noise::{Period, closest, hash, layers, lerp, smooth, unit};
use super::{Point, Recipe, RecipeKind};

/// `u` goes right and `v` goes down, from 0 to 1.
pub(super) fn point(recipe: &Recipe, u: f32, v: f32) -> Point {
    let pattern = Pattern { recipe, u, v };
    match recipe.kind {
        RecipeKind::Bark => pattern.bark(),
        RecipeKind::Leaf => pattern.leaf(),
        RecipeKind::Soil => pattern.soil(),
        RecipeKind::Stone => pattern.stone(),
        RecipeKind::Wood => pattern.wood(),
        RecipeKind::Metal => pattern.metal(),
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|channel| lerp(a[channel], b[channel], t))
}

fn fraction(value: f32) -> f32 {
    value - value.floor()
}

/// How much of one thing shows over another, by which of the two is higher there: it
/// comes out of the other instead of fading into it.
fn above(height: f32, other: f32) -> f32 {
    smooth(-0.06, 0.06, height - other)
}

struct Pattern<'a> {
    recipe: &'a Recipe,
    u: f32,
    v: f32,
}

impl Pattern<'_> {
    /// `salt` tells apart the patterns of a recipe.
    fn seed(&self, salt: u32) -> u32 {
        hash(self.recipe.seed, salt, 0)
    }

    fn layers(&self, period: Period, count: u32, salt: u32) -> f32 {
        let pixels = self.recipe.pixels;
        layers(self.u, self.v, period, count, self.seed(salt), pixels)
    }

    /// `long` divided by the stretch, at least once from side to side.
    fn stretched(&self, long: u32) -> u32 {
        ((long as f32 / self.recipe.stretch).round() as u32).max(1)
    }

    /// How much of the accent there is where a pattern is at `value`. None for an
    /// amount of 0, and all for 1.
    fn accent(&self, value: f32) -> f32 {
        // Layers of noise are rarely far from the middle.
        let spread = (value - 0.5) * 2.0 + 0.5;
        let edge = 1.1 - 1.2 * self.recipe.accent_amount;
        smooth(edge - 0.1, edge + 0.1, spread.clamp(0.0, 1.0))
    }

    fn bark(&self) -> Point {
        let recipe = self.recipe;
        let scale = recipe.scale;
        let plates: Period = (scale, self.stretched(scale));
        // Bends the cracks, by up to a third of a plate.
        let bend = (self.layers((scale, scale), 3, 1) - 0.5) * 1.2 / scale as f32;
        let plate = closest(self.u + bend, self.v, plates, 0.45, self.seed(2));
        let top = smooth(0.02, 0.4, plate.second - plate.distance);
        let grain = self.layers((scale * 4, self.stretched(scale * 4)), 4, 3);
        let height = top * 0.7 + grain * 0.3;
        let tint = (unit(hash(plate.id, 2, 0)) - 0.5) * 0.3;
        let lichen = self.accent(self.layers((scale, scale), 4, 4)) * top;
        let color = mix(recipe.dark, recipe.light, height * 1.1 - 0.1 + tint * top);
        Point {
            height,
            color: mix(color, recipe.accent, lichen * 0.85),
            roughness: recipe.roughness + (0.5 - height) * 0.1,
            metallic: 0.0,
            opacity: 1.0,
        }
    }

    fn soil(&self) -> Point {
        let recipe = self.recipe;
        let scale = recipe.scale;
        let ground = self.layers((scale, scale), 6, 1);
        let crumbs = self.layers((scale * 8, scale * 8), 3, 2);
        let earth = (ground * 0.6 + crumbs * 0.4 - 0.5) * 1.4 + 0.4;
        let pebble = closest(self.u, self.v, (scale * 2, scale * 2), 0.25, self.seed(3));
        let is_there = unit(hash(pebble.id, 2, 0)) < recipe.accent_amount;
        // Up to 0.25, so that it stays in its cell.
        let radius = 0.1 + 0.15 * unit(hash(pebble.id, 3, 0));
        let from_center = pebble.distance / radius;
        let dome = if is_there {
            (1.0 - from_center * from_center).max(0.0).sqrt()
        } else {
            0.0
        };
        // Half buried: loose earth covers its edge here and there.
        let inside = above(dome, 0.15 + earth * 0.5) * f32::from(u8::from(is_there));
        let shade = 0.7 + 0.5 * unit(hash(pebble.id, 4, 0));
        let stone = recipe.accent.map(|channel| (channel * shade).min(1.0));
        let color = mix(recipe.dark, recipe.light, earth);
        Point {
            height: lerp(earth * 0.6, 0.3 + dome * 0.5, inside),
            color: mix(color, stone, inside),
            roughness: recipe.roughness - 0.2 * inside,
            metallic: 0.0,
            opacity: 1.0,
        }
    }

    fn stone(&self) -> Point {
        let recipe = self.recipe;
        let scale = recipe.scale;
        let rock = self.layers((scale, scale), 7, 1);
        let cell = 1.0 / scale as f32;
        let bend_u = (self.layers((scale * 2, scale * 2), 4, 2) - 0.5) * cell;
        let bend_v = (self.layers((scale * 2, scale * 2), 4, 3) - 0.5) * cell;
        let blocks: Period = (scale, self.stretched(scale));
        let (u, v) = (self.u + bend_u, self.v + bend_v);
        let block = closest(u, v, blocks, 0.45, self.seed(4));
        let whole = smooth(0.0, 0.09, block.second - block.distance);
        // Each block stands at a height of its own.
        let step = unit(hash(block.id, 2, 0)) * 0.2 * whole;
        let height = ((rock - 0.5) * 1.2 + 0.45 + step) * (0.35 + 0.65 * whole);
        let shade = self.layers((scale * 4, scale * 4), 5, 5);
        // Moss holds on to what is low, the cracks first.
        let moss = self.accent(self.layers((scale, scale), 5, 6) + (0.4 - height) * 0.6);
        let color = mix(recipe.dark, recipe.light, height * 0.6 + shade * 0.5);
        Point {
            height: height + moss * 0.1 * shade,
            color: mix(color, recipe.accent.map(|c| c * (0.6 + 0.8 * shade)), moss),
            roughness: lerp(recipe.roughness + (0.5 - shade) * 0.2, 1.0, moss),
            metallic: 0.0,
            opacity: 1.0,
        }
    }

    fn wood(&self) -> Point {
        let recipe = self.recipe;
        let scale = recipe.scale;
        let across = scale.div_ceil(4);
        let cells: Period = (across, self.stretched(across * 4));
        let knot = closest(self.u, self.v, cells, 0.25, self.seed(1));
        let is_there = unit(hash(knot.id, 2, 0)) < recipe.accent_amount;
        // 1 at the center and 0 before the end of its cell.
        let near = if is_there {
            (1.0 - knot.distance * 4.0).max(0.0)
        } else {
            0.0
        };
        let sway = self.layers((2, 1), 3, 2) - 0.5;
        // Whole from side to side, so that the rings go around.
        let ring = self.u * scale as f32 + sway * scale as f32 * 0.4 + near * near * 3.0;
        let late = fraction(ring);
        // Slowly darker, and then suddenly light again.
        let line = smooth(0.3, 0.9, late) * (1.0 - smooth(0.9, 1.0, late));
        let fine = scale * 16;
        let fibers = self.layers((fine, self.stretched(fine).div_ceil(2)), 3, 3);
        let core = smooth(0.35, 0.7, near);
        let light = 0.85 - line * 0.55 + (fibers - 0.5) * 0.7;
        Point {
            height: 0.75 - line * 0.35 + (fibers - 0.5) * 0.5 - core * 0.2,
            color: mix(
                mix(recipe.dark, recipe.light, light),
                recipe.accent,
                core * 0.85,
            ),
            roughness: recipe.roughness + line * 0.1,
            metallic: 0.0,
            opacity: 1.0,
        }
    }

    fn metal(&self) -> Point {
        let recipe = self.recipe;
        let scale = recipe.scale;
        let fine = scale * 32;
        let brushed = self.layers((self.stretched(fine), fine), 3, 1);
        let stain = self.layers((scale, scale), 4, 2);
        let grit = self.layers((scale * 12, scale * 12), 4, 3);
        let rust = self.accent(self.layers((scale, scale), 6, 4));
        let bare = mix(recipe.dark, recipe.light, (brushed - 0.5) * 1.5 + 0.5);
        let rough = recipe.roughness + (brushed - 0.5) * 0.2 + (stain - 0.5) * 0.2;
        let crust = recipe.accent.map(|channel| channel * (0.4 + 1.2 * grit));
        Point {
            height: lerp(0.4 + (brushed - 0.5) * 0.4, 0.5 + grit * 0.5, rust),
            color: mix(bare, crust, rust),
            roughness: lerp(rough, 0.9, rust),
            metallic: 1.0 - rust,
            opacity: 1.0,
        }
    }

    fn leaf(&self) -> Point {
        let recipe = self.recipe;
        let veins = recipe.scale as f32;
        let side = self.u - 0.5;
        let out = side.abs();
        // From the base to the tip, with a margin around.
        let along = ((1.0 - self.v - 0.03) / 0.94).clamp(0.0, 1.0);
        // Round at the base and sharp at the tip; its widest, at a third, is 1.
        let outline = along.sqrt() * (1.0 - along) * 2.598;
        let tooth = 1.0 - 0.07 * fraction(along * veins * 3.0);
        let width = 0.46 / recipe.stretch * outline * tooth;
        let inside = width - out;
        // One texel wide, for a smooth edge.
        let opacity = if width > 0.0 {
            (inside * recipe.pixels as f32 + 0.5).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let middle = 1.0 - smooth(0.002, 0.012, out);
        // They leave in turns from each side of the middle one, towards the tip.
        let turn = if side < 0.0 { 0.5 } else { 0.0 };
        let from_vein = (fraction((along - out * 0.9) * veins + turn) - 0.5).abs() / veins;
        let border = (out / width.max(0.001)).min(1.0);
        let branch = (1.0 - smooth(0.0, 0.007, from_vein)) * (1.0 - border * 0.7);
        let vein = middle.max(branch * 0.8);

        let mottled = self.layers((6, 6), 5, 1);
        // The outside keeps the colors, or the edge would be dark from afar.
        let autumn = self.accent(self.layers((3, 3), 5, 2) + (border - 0.5) * 0.3);
        let color = mix(recipe.dark, recipe.light, mottled * 0.7 + vein * 0.5);
        let bulge = (from_vein * veins * 2.0).min(1.0);
        Point {
            height: 0.5 + bulge * 0.3 - vein * 0.3 + (mottled - 0.5) * 0.2,
            color: mix(
                color,
                recipe.accent.map(|c| c * (0.6 + 0.8 * mottled)),
                autumn,
            ),
            roughness: recipe.roughness + autumn * 0.2 + (mottled - 0.5) * 0.15,
            metallic: 0.0,
            opacity,
        }
    }
}
