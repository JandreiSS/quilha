//! Textures made from a few numbers instead of read from files.
//!
//! The same recipe gives the same bytes on any system and with any number of
//! threads, so only the recipe needs to be kept. All but leaves repeat without a
//! seam.

mod noise;
mod patterns;

use std::thread;

use image::RgbaImage;
use thiserror::Error;

/// Raise it when a recipe starts to give other pixels: caches and baked light
/// depend on it.
pub const RECIPE_VERSION: u32 = 1;

/// What the texture imitates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeKind {
    /// Plates split by cracks that go up the trunk. The accent is lichen.
    Bark,
    /// A single leaf with its tip up, transparent around it. The accent is the
    /// color of autumn, which comes in from the edge.
    Leaf,
    /// Loose earth. The accent is pebbles.
    Soil,
    /// Cracked rock. The accent is moss.
    Stone,
    /// A sawn board with the grain along V. The accent is knots.
    Wood,
    /// Brushed metal, with the lines along U. The accent is rust.
    Metal,
}

impl RecipeKind {
    pub const ALL: [Self; 6] = [
        Self::Bark,
        Self::Leaf,
        Self::Soil,
        Self::Stone,
        Self::Wood,
        Self::Metal,
    ];
}

/// Colors are linear RGB from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recipe {
    pub kind: RecipeKind,
    /// Another one gives another texture of the same kind.
    pub seed: u32,
    /// Of each side: 128, 256, 512, 1024 or 2048.
    pub pixels: u32,
    /// How many plates, blocks, rings or veins there are from side to side: 1 to 32.
    pub scale: u32,
    /// How much longer than wide the pattern is: 1 to 16.
    pub stretch: f32,
    /// From the lowest to the highest point, in parts of the side of the texture:
    /// 0 to 0.2. In a texture of 1 m, 0.02 is 2 cm.
    pub relief: f32,
    /// Color of what is deep.
    pub dark: [f32; 3],
    /// Color of what is high.
    pub light: [f32; 3],
    /// 0 is a mirror-like highlight, 1 is fully matte.
    pub roughness: f32,
    pub accent: [f32; 3],
    /// Roughly how much of the accent there is, from 0 to 1.
    pub accent_amount: f32,
}

/// What makes a [`Recipe`] impossible to follow.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum RecipeError {
    #[error("pixels is {0}. Use 128, 256, 512, 1024 or 2048")]
    Pixels(u32),
    #[error("{field} is {value}. Use a number from {least} to {most}")]
    OutOfRange {
        field: &'static str,
        value: f32,
        least: f32,
        most: f32,
    },
}

/// The images of a material, all of the same size, with the first row at the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Painted {
    /// sRGB, with the opacity in alpha.
    pub color: RgbaImage,
    /// Linear, as in glTF: roughness in green and metallic in blue. Red is 255,
    /// kept for occlusion. Alpha is the height, for mixing materials on a terrain.
    pub surface: RgbaImage,
    /// Linear, in tangent space, with green pointing up in the image.
    pub normal: RgbaImage,
}

/// What a pattern says of one place. All from 0 to 1.
struct Point {
    height: f32,
    color: [f32; 3],
    roughness: f32,
    metallic: f32,
    opacity: f32,
}

impl Recipe {
    pub const MAX_SCALE: u32 = 32;
    pub const MAX_STRETCH: f32 = 16.0;
    pub const MAX_RELIEF: f32 = 0.2;

    /// A good start for each kind.
    pub fn new(kind: RecipeKind) -> Self {
        let recipe = Self {
            kind,
            seed: 1,
            pixels: 1024,
            scale: 8,
            stretch: 1.0,
            relief: 0.02,
            dark: [0.0; 3],
            light: [0.0; 3],
            roughness: 0.9,
            accent: [0.0; 3],
            accent_amount: 0.0,
        };
        match kind {
            RecipeKind::Bark => Self {
                stretch: 4.0,
                relief: 0.03,
                dark: [0.035, 0.022, 0.014],
                light: [0.23, 0.16, 0.105],
                accent: [0.3, 0.34, 0.2],
                accent_amount: 0.15,
                ..recipe
            },
            RecipeKind::Leaf => Self {
                pixels: 512,
                stretch: 1.8,
                relief: 0.01,
                dark: [0.03, 0.11, 0.015],
                light: [0.12, 0.27, 0.045],
                roughness: 0.55,
                accent: [0.55, 0.19, 0.02],
                ..recipe
            },
            RecipeKind::Soil => Self {
                scale: 6,
                dark: [0.045, 0.028, 0.017],
                light: [0.17, 0.11, 0.07],
                roughness: 0.95,
                accent: [0.25, 0.23, 0.2],
                accent_amount: 0.2,
                ..recipe
            },
            RecipeKind::Stone => Self {
                scale: 4,
                dark: [0.09, 0.088, 0.085],
                light: [0.36, 0.35, 0.33],
                roughness: 0.85,
                accent: [0.06, 0.11, 0.025],
                ..recipe
            },
            RecipeKind::Wood => Self {
                scale: 10,
                stretch: 8.0,
                relief: 0.003,
                dark: [0.17, 0.08, 0.032],
                light: [0.46, 0.27, 0.13],
                roughness: 0.65,
                accent: [0.06, 0.026, 0.012],
                accent_amount: 0.2,
                ..recipe
            },
            RecipeKind::Metal => Self {
                scale: 4,
                stretch: 16.0,
                relief: 0.001,
                dark: [0.42, 0.42, 0.43],
                light: [0.62, 0.61, 0.6],
                roughness: 0.35,
                accent: [0.26, 0.085, 0.025],
                ..recipe
            },
        }
    }

    pub fn validate(&self) -> Result<(), RecipeError> {
        if !matches!(self.pixels, 128 | 256 | 512 | 1024 | 2048) {
            return Err(RecipeError::Pixels(self.pixels));
        }
        let single = [
            ("scale", self.scale as f32, 1.0, Self::MAX_SCALE as f32),
            ("stretch", self.stretch, 1.0, Self::MAX_STRETCH),
            ("relief", self.relief, 0.0, Self::MAX_RELIEF),
            ("roughness", self.roughness, 0.0, 1.0),
            ("accent_amount", self.accent_amount, 0.0, 1.0),
        ];
        let colors = [
            ("dark", self.dark),
            ("light", self.light),
            ("accent", self.accent),
        ];
        let colors = colors
            .into_iter()
            .flat_map(|(field, color)| color.map(|value| (field, value, 0.0, 1.0)));
        for (field, value, least, most) in single.into_iter().chain(colors) {
            // Also false for what is not a number.
            if !(least..=most).contains(&value) {
                return Err(RecipeError::OutOfRange {
                    field,
                    value,
                    least,
                    most,
                });
            }
        }
        Ok(())
    }

    /// Makes the images, on all the processors. Up to 48 MiB of them, at 2048.
    pub fn paint(&self) -> Result<Painted, RecipeError> {
        let threads = thread::available_parallelism().map_or(1, usize::from);
        self.paint_on(threads)
    }

    fn paint_on(&self, threads: usize) -> Result<Painted, RecipeError> {
        self.validate()?;
        let side = self.pixels as usize;
        let rows = side.div_ceil(threads.clamp(1, side));
        let mut heights = vec![0.0_f32; side * side];
        let mut color = vec![0_u8; side * side * 4];
        let mut surface = color.clone();

        thread::scope(|scope| {
            let parts = heights
                .chunks_mut(rows * side)
                .zip(color.chunks_mut(rows * side * 4))
                .zip(surface.chunks_mut(rows * side * 4));
            for (part, ((heights, color), surface)) in parts.enumerate() {
                scope.spawn(move || {
                    let texels = heights
                        .iter_mut()
                        .zip(color.as_chunks_mut::<4>().0)
                        .zip(surface.as_chunks_mut::<4>().0);
                    for (at, ((height, color), surface)) in texels.enumerate() {
                        let center = |pixel: usize| (pixel as f32 + 0.5) / side as f32;
                        let (u, v) = (center(at % side), center(part * rows + at / side));
                        let point = patterns::point(self, u, v);
                        *height = point.height.clamp(0.0, 1.0);
                        let [r, g, b] = point.color.map(srgb);
                        *color = [r, g, b, byte(point.opacity)];
                        *surface = [
                            255,
                            byte(point.roughness),
                            byte(point.metallic),
                            byte(*height),
                        ];
                    }
                });
            }
        });

        let normal = bumps_of(&heights, side, self.relief, threads);
        let image =
            |bytes| RgbaImage::from_raw(self.pixels, self.pixels, bytes).unwrap_or_default();
        Ok(Painted {
            color: image(color),
            surface: image(surface),
            normal: image(normal),
        })
    }
}

/// A normal map from the red of `height`, which goes around at the edges. `relief` is
/// how high white is, as a part of the width.
pub fn bumps(height: &RgbaImage, relief: f32) -> RgbaImage {
    let (width, tall) = height.dimensions();
    let heights: Vec<f32> = height.pixels().map(|p| f32::from(p.0[0]) / 255.0).collect();
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let bytes = bumps_of(&heights, width as usize, relief, threads);
    RgbaImage::from_raw(width, tall, bytes).unwrap_or_default()
}

fn bumps_of(heights: &[f32], side: usize, relief: f32, threads: usize) -> Vec<u8> {
    let tall = heights.len() / side.max(1);
    let mut normal = vec![0_u8; heights.len() * 4];
    if tall == 0 {
        return normal;
    }
    let rows = tall.div_ceil(threads.clamp(1, tall));
    // From the difference between two texels to a slope.
    let slope = relief * side as f32 * 0.5;
    thread::scope(|scope| {
        for (part, normal) in normal.chunks_mut(rows * side * 4).enumerate() {
            scope.spawn(move || {
                for (at, texel) in normal.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (at % side, part * rows + at / side);
                    let height = |x: usize, y: usize| heights[y % tall * side + x % side];
                    let right = height(x + 1, y) - height(x + side - 1, y);
                    let up = height(x, y + tall - 1) - height(x, y + 1);
                    *texel = normal_texel(right * slope, up * slope);
                }
            });
        }
    });
    normal
}

fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The sRGB byte of a linear value, less than one step from the exact curve. The
/// fit, by Ian Taylor, only takes square roots, which are the same everywhere.
fn srgb(linear: f32) -> u8 {
    let linear = linear.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        return byte(linear * 12.92);
    }
    let half = linear.sqrt();
    let quarter = half.sqrt();
    let eighth = quarter.sqrt();
    byte(0.662_002_7 * half + 0.684_122_1 * quarter - 0.323_583_6 * eighth - 0.022_541_147 * linear)
}

/// The normal of a surface that rises `right` and `up` meters per meter.
fn normal_texel(right: f32, up: f32) -> [u8; 4] {
    let length = (right * right + up * up + 1.0).sqrt();
    // The shaders take 128 for 0.
    let pack = |value: f32| (value / length * 127.5 + 128.0).round().clamp(0.0, 255.0) as u8;
    [pack(-right), pack(-up), pack(1.0), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small(kind: RecipeKind) -> Recipe {
        Recipe {
            pixels: 128,
            ..Recipe::new(kind)
        }
    }

    #[test]
    fn the_same_recipe_gives_the_same_bytes_on_any_number_of_threads() {
        for kind in RecipeKind::ALL {
            let recipe = small(kind);
            let alone = recipe.paint_on(1).unwrap();
            for threads in [3, 128, 1000] {
                assert!(alone == recipe.paint_on(threads).unwrap(), "{kind:?}");
            }
            let other = Recipe { seed: 2, ..recipe };
            assert!(alone.color != other.paint().unwrap().color, "{kind:?}");
        }
    }

    /// The mean difference between two columns, and between two rows.
    fn steps(image: &RgbaImage, a: u32, b: u32) -> [f32; 2] {
        let side = image.width();
        let mean = |pixels: &dyn Fn(u32) -> ([u8; 4], [u8; 4])| {
            let sum: u32 = (0..side)
                .map(|at| {
                    let (a, b) = pixels(at);
                    let channels = a.iter().zip(&b);
                    channels
                        .map(|(a, b)| u32::from(a.abs_diff(*b)))
                        .sum::<u32>()
                })
                .sum();
            sum as f32 / side as f32
        };
        [
            mean(&|y| (image.get_pixel(a, y).0, image.get_pixel(b, y).0)),
            mean(&|x| (image.get_pixel(x, a).0, image.get_pixel(x, b).0)),
        ]
    }

    #[test]
    fn tiles_have_no_seam() {
        for kind in RecipeKind::ALL {
            if kind == RecipeKind::Leaf {
                continue;
            }
            let painted = small(kind).paint().unwrap();
            for image in [&painted.color, &painted.surface, &painted.normal] {
                let seam = steps(image, 127, 0);
                for (axis, seam) in seam.into_iter().enumerate() {
                    let worst = (0..127)
                        .map(|at| steps(image, at, at + 1)[axis])
                        .fold(0.0, f32::max);
                    // The seam is like any other line of the texture.
                    assert!(
                        seam <= worst * 1.2 + 1.0,
                        "{kind:?}, axis {axis}: {seam} against {worst}"
                    );
                }
            }
        }
    }

    #[test]
    fn only_leaves_have_holes_and_only_metal_is_metallic() {
        for kind in RecipeKind::ALL {
            let painted = small(kind).paint().unwrap();
            let opaque = painted.color.pixels().filter(|p| p[3] == 255).count();
            if kind == RecipeKind::Leaf {
                assert!((3000..11_000).contains(&opaque), "{opaque}");
                // Its edge never touches the edge of the image.
                for at in 0..128 {
                    for (x, y) in [(at, 0), (at, 127), (0, at), (127, at)] {
                        assert_eq!(painted.color.get_pixel(x, y)[3], 0, "{x}, {y}");
                    }
                }
            } else {
                assert_eq!(opaque, 128 * 128, "{kind:?}");
            }
            let metallic = painted.surface.pixels().any(|p| p[2] > 0);
            assert_eq!(metallic, kind == RecipeKind::Metal, "{kind:?}");
        }
    }

    #[test]
    fn rust_is_not_metallic() {
        let recipe = Recipe {
            accent_amount: 1.0,
            ..small(RecipeKind::Metal)
        };
        let painted = recipe.paint().unwrap();
        assert!(painted.surface.pixels().all(|p| p[2] == 0));
    }

    #[test]
    fn normals_point_away_from_what_is_higher() {
        assert_eq!(normal_texel(0.0, 0.0), [128, 128, 255, 255]);
        // Rises to the right, so it faces left.
        let [x, y, z, _] = normal_texel(1.0, 0.0);
        assert!(x < 128 && y == 128 && z > 128);
        let [x, y, ..] = normal_texel(0.0, 1.0);
        assert!(x == 128 && y < 128);
        let flat = Recipe {
            relief: 0.0,
            ..small(RecipeKind::Stone)
        };
        let normal = flat.paint().unwrap().normal;
        assert!(normal.pixels().all(|p| p.0 == [128, 128, 255, 255]));
    }

    #[test]
    fn colors_follow_the_srgb_curve() {
        for step in 0..=1000 {
            let linear = step as f32 / 1000.0;
            let exact = if linear <= 0.003_130_8 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            let error = (f32::from(srgb(linear)) - exact * 255.0).abs();
            assert!(error < 1.5, "{linear}: {error}");
        }
        assert_eq!((srgb(0.0), srgb(1.0)), (0, 255));
    }

    #[test]
    fn extremes_are_painted_and_what_passes_them_is_refused() {
        for kind in RecipeKind::ALL {
            Recipe::new(kind).validate().unwrap();
            for (scale, stretch, relief) in [(1, 1.0, 0.0), (1, 16.0, 0.2), (32, 16.0, 0.2)] {
                let recipe = Recipe {
                    seed: u32::MAX,
                    scale,
                    stretch,
                    relief,
                    accent_amount: 1.0,
                    ..small(kind)
                };
                recipe.paint().unwrap();
            }
        }
        let good = small(RecipeKind::Bark);
        assert_eq!(
            Recipe {
                pixels: 300,
                ..good
            }
            .paint(),
            Err(RecipeError::Pixels(300))
        );
        let bad = [
            Recipe { scale: 0, ..good },
            Recipe { scale: 33, ..good },
            Recipe {
                stretch: 0.5,
                ..good
            },
            Recipe {
                relief: f32::NAN,
                ..good
            },
            Recipe {
                light: [0.0, 1.5, 0.0],
                ..good
            },
            Recipe {
                accent_amount: f32::INFINITY,
                ..good
            },
        ];
        for recipe in bad {
            assert!(
                matches!(recipe.paint(), Err(RecipeError::OutOfRange { .. })),
                "{recipe:?}"
            );
        }
    }
}
