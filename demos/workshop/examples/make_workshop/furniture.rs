//! What stands or hangs in the rooms. Each piece is on its own origin and
//! faces `+Z`.

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use image::RgbaImage;
use quilha_engine::glam::{Mat4, Quat, Vec2, Vec3};
use serde_json::json;

use super::Parts;
use super::glb::{Glb, Surface, color, noise};
use super::materials::{Boards, Wood, metal, wood};
use super::shell::put;

/// Of the top: width, height and depth.
const BENCH: Vec3 = Vec3::new(2.2, 0.85, 0.65);

/// A bench against a wall, with a vise and a board of tools behind it.
pub fn bench(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let beech = wood(
        glb,
        &Wood {
            name: "beech",
            rgb: [190.0, 150.0, 106.0],
            contrast: 0.5,
            roughness: 0.46,
            worn: 0.35,
            salt: 360,
        },
    )?;
    let iron = glb.plain("blue iron", [0.045, 0.10, 0.15], 0.42);
    let steel = metal(glb, "tool steel", [0.62, 0.61, 0.59], 0.28);
    let red = glb.plain("red handle", [0.42, 0.035, 0.02], 0.3);
    let black = glb.plain("black rubber", [0.02, 0.02, 0.02], 0.7);
    let panel = glb.plain("pegboard", [0.33, 0.235, 0.15], 0.8);
    let drawing = glb.texture(&blueprint())?;
    let paper = glb.material(json!({
        "name": "blueprint",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": drawing }, "metallicFactor": 0.0, "roughnessFactor": 0.9,
        },
    }));

    let mut planks = Boards::default();
    const TOP: f32 = 0.06;
    let wide = BENCH.z / 5.0;
    for row in 0..5 {
        planks.add(
            Vec3::new(
                0.0,
                BENCH.y - TOP * 0.5,
                wide * (row as f32 + 0.5) - BENCH.z * 0.5,
            ),
            Vec3::new(BENCH.x, TOP, wide),
        );
    }
    let under = BENCH.y - TOP;
    for x in [-1.0, 1.0] {
        for z in [-0.25, 0.25] {
            planks.add(Vec3::new(x, under * 0.5, z), Vec3::new(0.09, under, 0.09));
        }
        planks.add(Vec3::new(x, 0.16, 0.0), Vec3::new(0.05, 0.09, 0.42));
        planks.add(Vec3::new(x, 0.72, 0.0), Vec3::new(0.05, 0.12, 0.42));
    }
    for z in [-0.25, 0.25] {
        planks.add(Vec3::new(0.0, 0.725, z), Vec3::new(1.92, 0.11, 0.035));
        planks.add(Vec3::new(0.0, 0.16, z), Vec3::new(1.92, 0.09, 0.035));
    }
    for row in 0..4 {
        planks.add(
            Vec3::new(0.0, 0.215, 0.125 * (row as f32 - 1.5)),
            Vec3::new(1.9, 0.02, 0.118),
        );
    }
    // Two drawers at the right.
    planks.add(Vec3::new(0.66, 0.52, -0.01), Vec3::new(0.56, 0.30, 0.52));
    let mut metal_parts = Surface::default();
    for y in [0.45, 0.595] {
        planks.add(Vec3::new(0.66, y, 0.262), Vec3::new(0.52, 0.135, 0.02));
        let pull: Vec<Vec3> = (0..=16)
            .map(|i| {
                let (sin, cos) = (i as f32 / 16.0 * PI).sin_cos();
                Vec3::new(0.66 - cos * 0.055, y, 0.27 + 0.028 * sin.max(0.0).powf(0.4))
            })
            .collect();
        metal_parts.append(Surface::tube(&pull, 0.005, 10));
    }

    // The vise: its fixed jaw holds on to the edge, the other one slides.
    let front = BENCH.z * 0.5;
    let mut vise = Surface::default();
    let x = -0.72;
    put(
        &mut vise,
        Vec3::new(x, 0.77, front + 0.015),
        Vec3::new(0.2, 0.13, 0.03),
        0.006,
    );
    put(
        &mut vise,
        Vec3::new(x, 0.77, front + 0.085),
        Vec3::new(0.2, 0.13, 0.034),
        0.008,
    );
    let mut boss = Surface::lathe(
        &[
            (0.0, -0.03),
            (0.034, -0.03),
            (0.034, 0.0),
            (0.028, 0.03),
            (0.0, 0.03),
        ],
        32,
    );
    let to_front = Quat::from_rotation_x(FRAC_PI_2);
    boss.transform(Mat4::from_rotation_translation(
        to_front,
        Vec3::new(x, 0.755, front + 0.11),
    ));
    vise.append(boss);
    for (across, radius) in [(-0.065, 0.009), (0.0, 0.012), (0.065, 0.009)] {
        let end = if across == 0.0 { 0.16 } else { 0.1 };
        let at = |z: f32| Vec3::new(x + across, 0.755, front + z);
        metal_parts.append(rod(at(0.0), at(end), radius));
    }
    metal_parts.append(rod(
        Vec3::new(x - 0.07, 0.72, front + 0.153),
        Vec3::new(x + 0.07, 0.79, front + 0.153),
        0.006,
    ));
    for end in [-1.0, 1.0] {
        let mut knob = Surface::sphere(0.011);
        knob.transform(Mat4::from_translation(Vec3::new(
            x + end * 0.07,
            0.755 + end * 0.035,
            front + 0.153,
        )));
        metal_parts.append(knob);
    }

    // The board on the wall, and what hangs on it.
    let wall = -BENCH.z * 0.5;
    let mut board = Surface::default();
    put(
        &mut board,
        Vec3::new(0.0, 1.55, wall + 0.012),
        Vec3::new(2.0, 0.78, 0.016),
        0.003,
    );
    let mut rail = |center: Vec3, size: Vec3| planks.add(center, size);
    for side in [-1.0, 1.0] {
        rail(
            Vec3::new(side * 1.0, 1.55, wall + 0.015),
            Vec3::new(0.035, 0.85, 0.03),
        );
        rail(
            Vec3::new(0.0, 1.55 + side * 0.4075, wall + 0.015),
            Vec3::new(1.965, 0.035, 0.03),
        );
    }
    let mut tools = Tools {
        out: wall + 0.036,
        steel: metal_parts,
        red: Surface::default(),
        black: Surface::default(),
        wood: planks,
    };
    tools.saw(Vec2::new(-0.62, 1.68));
    tools.hammer(Vec2::new(-0.17, 1.60), 0.30);
    tools.hammer(Vec2::new(0.0, 1.62), 0.25);
    for (i, length) in [0.26, 0.225, 0.19, 0.16, 0.135].into_iter().enumerate() {
        tools.wrench(Vec2::new(0.17 + 0.075 * i as f32, 1.80), length);
    }
    for (i, length) in [0.13, 0.11, 0.15, 0.09].into_iter().enumerate() {
        tools.screwdriver(Vec2::new(0.60 + 0.085 * i as f32, 1.80), length);
    }
    tools.square(Vec2::new(-0.85, 1.32));
    tools.pliers(Vec2::new(0.24, 1.40));
    tools.pliers(Vec2::new(0.38, 1.40));
    tools.tape(Vec2::new(0.62, 1.38), 0.065);
    tools.tape(Vec2::new(0.80, 1.36), 0.05);

    let mut sheet = Surface::grid(12, 8, |s, t| {
        // One corner does not lie flat.
        let lift = (s + t - 1.55).max(0.0);
        let place = Vec3::new(
            (s - 0.5) * 0.48,
            0.0012 + lift * lift * 0.16,
            (0.5 - t) * 0.33,
        );
        (place, Vec2::new(s, 1.0 - t))
    });
    sheet.transform(Mat4::from_rotation_translation(
        Quat::from_rotation_y(0.16),
        Vec3::new(-0.17, BENCH.y, 0.05),
    ));
    Ok(vec![
        (beech, tools.wood.surface),
        (iron, vise),
        (steel, tools.steel),
        (red, tools.red),
        (black, tools.black),
        (panel, board),
        (paper, sheet),
    ])
}

/// Hangs tools at a place on the board, given along X and Y.
struct Tools {
    /// How far they are from the wall.
    out: f32,
    steel: Surface,
    red: Surface,
    black: Surface,
    wood: Boards,
}

impl Tools {
    fn place(&self, at: Vec2) -> Mat4 {
        Mat4::from_translation(at.extend(self.out))
    }

    fn peg(&mut self, at: Vec2) {
        let back = at.extend(self.out - 0.02);
        self.steel
            .append(rod(back, back + Vec3::new(0.0, 0.004, 0.035), 0.0025));
    }

    fn hammer(&mut self, at: Vec2, length: f32) {
        self.peg(at + Vec2::new(-0.022, 0.085));
        self.peg(at + Vec2::new(0.022, 0.085));
        let handle = Mat4::from_translation(Vec3::new(0.0, 0.1 - length * 0.5, 0.0));
        let size = Vec3::new(0.026, length, 0.018);
        self.wood.shaped(self.place(at) * handle, size, 0.008);
        let mut head = Surface::lathe(
            &[
                (0.0, -0.055),
                (0.013, -0.055),
                (0.015, -0.05),
                (0.015, -0.034),
                (0.011, -0.028),
                (0.013, 0.012),
                (0.010, 0.03),
                (0.002, 0.056),
                (0.0, 0.056),
            ],
            24,
        );
        head.transform(
            self.place(at) * Mat4::from_translation(Vec3::Y * 0.103) * Mat4::from_rotation_z(-1.5),
        );
        self.steel.append(head);
    }

    fn wrench(&mut self, at: Vec2, length: f32) {
        self.peg(at);
        let scale = length / 0.2;
        let place = self.place(at);
        let ring: Vec<Vec3> = (0..=24)
            .map(|i| {
                let (sin, cos) = (i as f32 / 24.0 * TAU).sin_cos();
                Vec3::new(sin, cos, 0.0) * 0.010 * scale
            })
            .collect();
        let mut part = Surface::tube(&ring, 0.0042 * scale, 10);
        put(
            &mut part,
            Vec3::Y * -length * 0.5,
            Vec3::new(0.012 * scale, length - 0.02 * scale, 0.005),
            0.002,
        );
        // The two sides of the open end.
        for side in [-1.0, 1.0] {
            let mut jaw = Surface::rounded(
                Vec3::new(0.009, 0.026, 0.0065) * Vec3::new(scale, scale, 1.0),
                0.0025,
                2,
                1.0,
            );
            jaw.transform(Mat4::from_rotation_translation(
                Quat::from_rotation_z(side * -0.25),
                Vec3::new(side * 0.0095 * scale, -length - 0.006 * scale, 0.0),
            ));
            part.append(jaw);
        }
        part.transform(place);
        self.steel.append(part);
    }

    fn screwdriver(&mut self, at: Vec2, length: f32) {
        let mut handle = Surface::lathe(
            &[
                (0.0, 0.09),
                (0.008, 0.09),
                (0.013, 0.083),
                (0.0145, 0.06),
                (0.012, 0.025),
                (0.0145, 0.008),
                (0.009, 0.0),
                (0.0, 0.0),
            ]
            .map(|(radius, height)| (radius, 0.09 - height)),
            20,
        );
        handle.transform(self.place(at) * Mat4::from_translation(Vec3::Y * -0.045));
        self.red.append(handle);
        let top = at - Vec2::Y * 0.04;
        self.steel.append(rod(
            top.extend(self.out),
            (top - Vec2::Y * length).extend(self.out),
            0.003,
        ));
        // It goes through a ring.
        let ring: Vec<Vec3> = (0..=16)
            .map(|i| {
                let (sin, cos) = (i as f32 / 16.0 * TAU).sin_cos();
                Vec3::new(sin * 0.017, -0.06, cos * 0.017)
            })
            .collect();
        let mut ring = Surface::tube(&ring, 0.002, 8);
        ring.transform(self.place(at));
        self.steel.append(ring);
    }

    fn pliers(&mut self, at: Vec2) {
        self.peg(at);
        let place = self.place(at);
        for side in [-1.0, 1.0] {
            let grip: Vec<Vec3> = [
                (0.004, -0.005),
                (0.018, -0.03),
                (0.027, -0.075),
                (0.024, -0.13),
            ]
            .map(|(x, y)| Vec3::new(side * x, y, 0.0))
            .to_vec();
            let mut grip = Surface::tube(&grip, 0.0062, 12);
            grip.transform(place);
            self.red.append(grip);
            let mut jaw = Surface::rounded(Vec3::new(0.011, 0.055, 0.009), 0.003, 2, 1.0);
            jaw.transform(
                place
                    * Mat4::from_rotation_translation(
                        Quat::from_rotation_z(side * 0.09),
                        Vec3::new(side * 0.006, 0.026, 0.0),
                    ),
            );
            self.steel.append(jaw);
        }
    }

    fn saw(&mut self, at: Vec2) {
        const LONG: f32 = 0.42;
        // From the handle, at the left, to the narrow end.
        let mut blade = Surface::default();
        for (side, z) in [(1.0, 0.0006), (-1.0, -0.0006)] {
            let mut face = Surface::grid(1, 1, |s, t| {
                let s = if side > 0.0 { s } else { 1.0 - s };
                let high = 0.12 - 0.075 * s;
                let place = Vec3::new(s * LONG, -high * (1.0 - t), z);
                (place, Vec2::new(s, t))
            });
            face.transform(self.place(at + Vec2::new(-0.16, 0.05)));
            blade.append(face);
        }
        self.steel.append(blade);
        let grip: Vec<Vec3> = (0..=24)
            .map(|i| {
                let (sin, cos) = (i as f32 / 24.0 * TAU).sin_cos();
                Vec3::new(-0.185 + sin * 0.034, -0.005 + cos * 0.055, 0.0)
            })
            .collect();
        let mut grip = Surface::tube(&grip, 0.012, 14);
        grip.transform(self.place(at));
        self.red.append(grip);
        self.peg(at + Vec2::new(-0.185, 0.036));
        self.peg(at + Vec2::new(0.18, 0.0));
    }

    fn square(&mut self, at: Vec2) {
        self.peg(at + Vec2::new(0.03, 0.02));
        let place = self.place(at);
        self.wood.shaped(
            place * Mat4::from_translation(Vec3::Y * 0.06),
            Vec3::new(0.034, 0.16, 0.016),
            0.004,
        );
        let mut blade = Surface::block(Vec3::new(0.26, 0.04, 0.0015), Vec2::ONE, Vec3::X);
        blade.transform(place * Mat4::from_translation(Vec3::new(0.145, 0.118, 0.0)));
        self.steel.append(blade);
    }

    fn tape(&mut self, at: Vec2, radius: f32) {
        let mut roll = Surface::lathe(
            &[
                (radius * 0.62, -0.012),
                (radius, -0.012),
                (radius, 0.012),
                (radius * 0.62, 0.012),
                (radius * 0.62, -0.012),
            ],
            40,
        );
        roll.transform(self.place(at) * Mat4::from_rotation_x(FRAC_PI_2));
        self.black.append(roll);
        self.peg(at + Vec2::Y * radius * 0.6);
    }
}

fn rod(from: Vec3, to: Vec3, radius: f32) -> Surface {
    let mut surface = Surface::tube(&[from, to], radius, 12);
    let mut cap = Surface::lathe(
        &[
            (radius, 0.0),
            (radius * 0.75, radius * 0.25),
            (0.0, radius * 0.35),
        ],
        12,
    );
    cap.transform(Mat4::from_rotation_translation(
        Quat::from_rotation_arc(Vec3::Y, (to - from).normalize_or(Vec3::Y)),
        to,
    ));
    surface.append(cap);
    surface
}

/// White lines on blue: the crate, from the front and from the side.
fn blueprint() -> RgbaImage {
    let (width, height) = (512_u32, 352_u32);
    RgbaImage::from_fn(width, height, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let edge = x.min(511 - x).min(y.min(351 - y));
        let frame = |left: i32, top: i32, w: i32, h: i32| {
            let (dx, dy) = (x - left, y - top);
            let inside = (0..=w).contains(&dx) && (0..=h).contains(&dy);
            inside && (dx < 2 || dx > w - 2 || dy < 2 || dy > h - 2)
        };
        let slats = |left: i32| (0..4).any(|i| frame(left, 80 + i * 40, 160, 34));
        let line = (10..12).contains(&edge)
            || slats(50)
            || slats(270)
            || frame(50, 80, 26, 154)
            || frame(184, 80, 26, 154)
            || frame(340, 270, 150, 60)
            || (y == 256 && (50..=210).contains(&x))
            || ((x == 50 || x == 210) && (248..264).contains(&y))
            || (y == 256 && (270..=430).contains(&x))
            || ((290..310).contains(&y) && y % 9 < 2 && (350..470 - (y % 5) * 9).contains(&x));
        let grid = x % 16 == 0 || y % 16 == 0;
        let shade = 0.95 + 0.1 * noise(x as u32 / 3, y as u32 / 3);
        if line {
            color([196.0, 208.0, 222.0], shade)
        } else if grid {
            color([52.0, 86.0, 132.0], shade)
        } else {
            color([36.0, 66.0, 112.0], shade)
        }
    })
}

/// Open steel shelves full of boxes.
pub fn shelf(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let paint = glb.plain("grey steel", [0.21, 0.235, 0.25], 0.42);
    let ply = wood(
        glb,
        &Wood {
            name: "plywood",
            rgb: [190.0, 150.0, 104.0],
            contrast: 0.35,
            roughness: 0.68,
            worn: 0.5,
            salt: 380,
        },
    )?;
    let ribs = glb.texture(&RgbaImage::from_fn(128, 128, |x, y| {
        let rib = 0.95 + 0.05 * (x as f32 / 128.0 * TAU * 16.0).sin();
        color(
            [168.0, 124.0, 80.0],
            rib * (0.93 + 0.1 * noise(x / 2, y / 6)),
        )
    }))?;
    let cardboard = glb.material(json!({
        "name": "cardboard",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": ribs }, "metallicFactor": 0.0, "roughnessFactor": 0.92,
        },
    }));
    let tape = glb.plain("tape", [0.40, 0.26, 0.12], 0.25);
    let label = glb.plain("label", [0.78, 0.77, 0.72], 0.8);
    let tin = metal(glb, "tin", [0.7, 0.69, 0.66], 0.3);
    let cans = [
        glb.plain("red paint", [0.45, 0.06, 0.035], 0.4),
        glb.plain("ochre paint", [0.55, 0.33, 0.06], 0.4),
        glb.plain("blue paint", [0.05, 0.15, 0.27], 0.4),
    ];
    let hemp = glb.plain("hemp", [0.42, 0.31, 0.17], 0.95);

    let size = Vec3::new(1.8, 2.0, 0.45);
    let mut frame = Surface::default();
    for x in [-1.0, 1.0] {
        for z in [-1.0, 1.0] {
            let corner = Vec3::new(x * size.x * 0.5, size.y * 0.5, z * size.z * 0.5);
            // An angle: one plate along each side.
            let along = Vec3::new(0.04, size.y, 0.004);
            let across = Vec3::new(0.004, size.y, 0.04);
            put(
                &mut frame,
                corner - Vec3::new(x * 0.02, 0.0, z * 0.002),
                along,
                0.001,
            );
            put(
                &mut frame,
                corner - Vec3::new(x * 0.002, 0.0, z * 0.02),
                across,
                0.001,
            );
        }
    }
    let mut decks = Boards::default();
    let floors = [0.12, 0.64, 1.16, 1.68];
    for y in floors {
        decks.add(
            Vec3::new(0.0, y - 0.009, 0.0),
            Vec3::new(size.x - 0.012, 0.018, size.z - 0.012),
        );
        for z in [-1.0, 1.0] {
            put(
                &mut frame,
                Vec3::new(0.0, y - 0.03, z * (size.z * 0.5 - 0.006)),
                Vec3::new(size.x - 0.01, 0.045, 0.003),
                0.001,
            );
        }
    }

    let (mut boxes, mut strips, mut labels) = <(Surface, Surface, Surface)>::default();
    let mut carton = |x: f32, floor: f32, size: Vec3, turn: f32| {
        let place = Mat4::from_rotation_translation(
            Quat::from_rotation_y(turn),
            Vec3::new(x, floor + size.y * 0.5, 0.0),
        );
        let add = |to: &mut Surface, center: Vec3, size: Vec3, radius: f32| {
            let mut part = Surface::rounded(size, radius, 2, 0.35);
            part.transform(place * Mat4::from_translation(center));
            to.append(part);
        };
        add(&mut boxes, Vec3::ZERO, size, 0.004);
        let around = Vec3::new(0.05, size.y * 0.35, size.z) + Vec3::new(0.0, 0.0012, 0.0012);
        let high = Vec3::Y * (size.y * 0.325);
        add(&mut strips, high, around, 0.0005);
        let front = Vec3::new(size.x * 0.24, -size.y * 0.12, size.z * 0.5);
        add(&mut labels, front, Vec3::new(0.09, 0.06, 0.0015), 0.0005);
    };
    for (x, floor, width, height, depth, turn) in [
        (-0.60, 0, 0.46, 0.36, 0.36, 0.03),
        (-0.06, 0, 0.42, 0.30, 0.34, -0.05),
        (0.52, 0, 0.55, 0.40, 0.37, 0.02),
        (-0.55, 1, 0.50, 0.28, 0.35, -0.03),
        (0.63, 1, 0.34, 0.34, 0.32, 0.06),
        (-0.66, 2, 0.32, 0.24, 0.30, 0.04),
        (-0.24, 2, 0.38, 0.33, 0.34, -0.02),
        (0.56, 3, 0.48, 0.26, 0.34, 0.05),
        (-0.05, 3, 0.40, 0.21, 0.32, -0.04),
    ] {
        let floor = floors[floor as usize];
        carton(x, floor, Vec3::new(width, height, depth), turn);
    }

    let mut paints: [Surface; 3] = Default::default();
    let mut tins = Surface::default();
    for (i, (x, z, floor)) in [
        (0.10, 0.06, 1),
        (0.27, 0.04, 1),
        (0.19, -0.11, 1),
        (0.20, 0.05, 2),
        (0.38, 0.07, 2),
        (0.56, 0.03, 2),
        (0.73, 0.08, 2),
        (0.47, -0.11, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let mut side = Surface::lathe(&[(0.076, 0.012), (0.076, 0.158)], 40);
        let mut ends = Surface::lathe(
            &[
                (0.0, 0.0),
                (0.079, 0.0),
                (0.079, 0.012),
                (0.076, 0.014),
                (0.076, 0.156),
                (0.079, 0.158),
                (0.079, 0.17),
                (0.070, 0.17),
                (0.068, 0.162),
                (0.0, 0.162),
            ],
            40,
        );
        let place = Mat4::from_translation(Vec3::new(x, floors[floor as usize], z));
        for position in &mut side.positions {
            position.x *= 1.008;
            position.z *= 1.008;
        }
        side.transform(place);
        ends.transform(place);
        paints[i % 3].append(side);
        tins.append(ends);
    }

    // A coil of rope.
    let coil: Vec<Vec3> = (0..=300)
        .map(|i| {
            let turn = i as f32 / 300.0 * 5.0;
            let (sin, cos) = (turn * TAU).sin_cos();
            let radius = 0.135 + 0.008 * (turn * 2.3 * TAU).sin();
            Vec3::new(
                -0.62 + sin * radius,
                floors[3] + 0.012 + 0.021 * turn,
                cos * radius,
            )
        })
        .collect();
    let rope = Surface::tube(&coil, 0.0115, 10);

    let mut parts = vec![
        (paint, frame),
        (ply, decks.surface),
        (cardboard, boxes),
        (tape, strips),
        (label, labels),
        (tin, tins),
        (hemp, rope),
    ];
    parts.extend(cans.into_iter().zip(paints));
    Ok(parts)
}

/// Hangs from a beam half a meter above. The origin is the center of the rim
/// of its shade, where the scene puts its light.
pub fn lamp(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let enamel = glb.plain("green enamel", [0.022, 0.075, 0.055], 0.18);
    // Lit by the bulb, which the light of the scene is below of.
    let white = glb.material(json!({
        "name": "white enamel", "emissiveFactor": [0.62, 0.44, 0.27],
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.8, 0.78, 0.72, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.35,
        },
    }));
    let brass = metal(glb, "brass", [0.72, 0.52, 0.25], 0.32);
    let cord = glb.plain("cord", [0.02, 0.02, 0.02], 0.7);
    let outside = [
        (0.213, 0.0),
        (0.215, 0.004),
        (0.208, 0.03),
        (0.18, 0.075),
        (0.125, 0.118),
        (0.07, 0.142),
        (0.042, 0.165),
        (0.036, 0.2),
        (0.0, 0.2),
    ];
    let shade = Surface::lathe(&super::glb::shapes::smooth_profile(&outside), 72);
    let mut inside = vec![(0.03, 0.142), (0.066, 0.136), (0.121, 0.113)];
    inside.extend([(0.176, 0.071), (0.204, 0.028), (0.211, 0.003), (0.213, 0.0)]);
    let inside = Surface::lathe(&super::glb::shapes::smooth_profile(&inside), 72);
    let mut socket = Surface::lathe(
        &[
            (0.0, 0.07),
            (0.02, 0.07),
            (0.022, 0.1),
            (0.03, 0.142),
            (0.0, 0.142),
        ],
        32,
    );
    let mut cap = Surface::lathe(
        &[
            (0.036, 0.198),
            (0.034, 0.215),
            (0.018, 0.23),
            (0.006, 0.245),
            (0.0, 0.245),
        ],
        32,
    );
    cap.append(Surface::lathe(
        &[
            (0.0, 0.47),
            (0.012, 0.47),
            (0.045, 0.49),
            (0.045, 0.502),
            (0.0, 0.502),
        ],
        40,
    ));
    socket.append(cap);
    let line = Surface::tube(&[Vec3::Y * 0.24, Vec3::Y * 0.48], 0.0038, 12);
    Ok(vec![
        (enamel, shade),
        (white, inside),
        (brass, socket),
        (cord, line),
    ])
}
