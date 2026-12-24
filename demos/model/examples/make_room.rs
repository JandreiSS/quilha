//! Writes the models of `scenes/room.ron` to `assets/room`. Everything is
//! computed here, so they have no third-party content:
//!
//! `cargo run --release -p demo-model --example make_room`
//!
//! Each piece of furniture stands on its own origin, in meters, facing `+Z`.

use std::error::Error;
use std::f32::consts::{PI, TAU};
use std::path::Path;

use image::{Rgba, RgbaImage};
use quilha_engine::glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use serde_json::json;

mod glb;
use glb::{Glb, Surface, color, noise};

type Parts = Vec<(usize, Surface)>;
type Build = fn(&mut Glb) -> Result<Parts, Box<dyn Error>>;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/room");
    std::fs::create_dir_all(&folder)?;
    let models: [(&str, Build); 12] = [
        ("floor", floor),
        ("walls", walls),
        ("window", window),
        ("curtain", curtain),
        ("rug", rug),
        ("armchair", armchair),
        ("table", table),
        ("sideboard", sideboard),
        ("bookcase", bookcase),
        ("lamp", lamp),
        ("painting", painting),
        ("plant", plant),
    ];
    for (name, build) in models {
        let mut glb = Glb::default();
        let parts = build(&mut glb)?;
        let mesh = glb.mesh(name, &parts);
        let bytes = glb.finish("Quilha make_room", json!([{ "name": name, "mesh": mesh }]))?;
        let path = folder.join(format!("{name}.glb"));
        std::fs::write(&path, &bytes)?;
        println!("{} ({} KB)", path.display(), bytes.len() / 1024);
    }
    Ok(())
}

/// Size of the room inside: width along X, height and depth along Z. Its floor
/// is centered at the origin.
const ROOM: Vec3 = Vec3::new(6.0, 2.8, 5.0);
/// Thick enough for the light baked on one side not to reach the other.
const WALL: f32 = 0.3;
/// Hole in the wall at `-X`: center along Z, bottom, width and height.
const WINDOW: (f32, f32, f32, f32) = (-0.45, 0.85, 1.9, 1.55);

// The room itself.

fn floor(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let colors = glb.texture(&boards_color())?;
    let relief = glb.texture(&relief(BOARDS, 1.0, boards_height))?;
    let varnish = glb.texture(&boards_roughness())?;
    let boards = glb.material(json!({
        "name": "oak boards",
        "normalTexture": { "index": relief, "scale": 0.6 },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": colors },
            "metallicRoughnessTexture": { "index": varnish }, "metallicFactor": 0.0,
        },
    }));
    // The boards run along X. One texture covers 2 m by 1 m.
    let size = Vec3::new(ROOM.x + WALL, 0.2, ROOM.z + WALL);
    let mut slab = Surface::block(size, Vec2::new(2.0, 1.0), Vec3::X);
    slab.transform(Mat4::from_translation(Vec3::NEG_Y * 0.1));
    Ok(vec![(boards, slab)])
}

fn walls(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let relief = glb.texture(&relief((512, 512), 1.0, plaster_height))?;
    let mut plaster = |name, rgb: [f32; 3]| {
        glb.material(json!({
            "name": name,
            "normalTexture": { "index": relief, "scale": 0.14 },
            "pbrMetallicRoughness": {
                "baseColorFactor": [rgb[0], rgb[1], rgb[2], 1.0],
                "metallicFactor": 0.0, "roughnessFactor": 0.92,
            },
        }))
    };
    let white = plaster("white plaster", [0.78, 0.75, 0.70]);
    let green = plaster("green plaster", [0.22, 0.32, 0.27]);
    let red = plaster("terracotta plaster", [0.62, 0.27, 0.16]);
    let trim = glb.plain("white trim", [0.8, 0.79, 0.76], 0.45);

    let half = ROOM * 0.5;
    let block = |min: Vec3, max: Vec3| {
        let mut surface = Surface::block(max - min, Vec2::splat(1.5), Vec3::X);
        surface.transform(Mat4::from_translation((min + max) * 0.5));
        surface
    };
    // The side walls go past the others and close the corners.
    let depth = half.z + WALL;
    let (z, bottom, width, height) = WINDOW;
    let (left, right) = (z - width * 0.5, z + width * 0.5);
    let outside = -half.x - WALL;
    let mut window_wall = Surface::default();
    for (min, max) in [
        (
            Vec3::new(outside, 0.0, -depth),
            Vec3::new(-half.x, ROOM.y, left),
        ),
        (
            Vec3::new(outside, 0.0, right),
            Vec3::new(-half.x, ROOM.y, depth),
        ),
        (
            Vec3::new(outside, 0.0, left),
            Vec3::new(-half.x, bottom, right),
        ),
        (
            Vec3::new(outside, bottom + height, left),
            Vec3::new(-half.x, ROOM.y, right),
        ),
    ] {
        window_wall.append(block(min, max));
    }
    window_wall.append(block(
        Vec3::new(outside, ROOM.y, -depth),
        Vec3::new(half.x + WALL, ROOM.y + WALL, depth),
    ));
    window_wall.append(block(
        Vec3::new(-half.x, 0.0, half.z),
        Vec3::new(half.x, ROOM.y, depth),
    ));
    let back = block(
        Vec3::new(-half.x, 0.0, -depth),
        Vec3::new(half.x, ROOM.y, -half.z),
    );
    let side = block(
        Vec3::new(half.x, 0.0, -depth),
        Vec3::new(half.x + WALL, ROOM.y, depth),
    );

    // Baseboards, and a molding under the ceiling.
    let mut boards = Surface::default();
    // They go into the floor and the ceiling, which hides their round edges.
    for (bottom, height, thickness) in [(-0.01, 0.12, 0.018), (ROOM.y - 0.07, 0.08, 0.05)] {
        let y = bottom + height * 0.5;
        for side in [-1.0, 1.0] {
            let mut along_x =
                Surface::rounded(Vec3::new(ROOM.x, height, thickness * 2.0), 0.006, 2, 1.0);
            along_x.transform(Mat4::from_translation(Vec3::new(0.0, y, side * half.z)));
            boards.append(along_x);
            let mut along_z =
                Surface::rounded(Vec3::new(thickness * 2.0, height, ROOM.z), 0.006, 2, 1.0);
            along_z.transform(Mat4::from_translation(Vec3::new(side * half.x, y, 0.0)));
            boards.append(along_z);
        }
    }
    Ok(vec![
        (white, window_wall),
        (green, back),
        (red, side),
        (trim, boards),
    ])
}

/// Frame, bars and sill, centered on the inner side of the hole and facing
/// `+Z`, which the scene turns towards the room.
fn window(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let paint = glb.plain("white paint", [0.82, 0.81, 0.78], 0.35);
    let steel = glb.material(json!({
        "name": "steel",
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.6, 0.58, 0.55, 1.0], "metallicFactor": 1.0, "roughnessFactor": 0.3,
        },
    }));
    let (_, _, width, height) = WINDOW;
    let mut frame = Surface::default();
    let mut bar = |center: Vec3, size: Vec3| {
        let mut surface = Surface::rounded(size, 0.008, 2, 1.0);
        surface.transform(Mat4::from_translation(center));
        frame.append(surface);
    };
    let deep = -WALL * 0.6;
    for side in [-1.0, 1.0] {
        let x = side * (width * 0.5 - 0.03);
        bar(Vec3::new(x, 0.0, deep), Vec3::new(0.06, height, 0.09));
        let y = side * (height * 0.5 - 0.03);
        bar(Vec3::new(0.0, y, deep), Vec3::new(width, 0.06, 0.09));
        // The casing on the wall.
        let x = side * (width * 0.5 + 0.045);
        bar(Vec3::new(x, 0.0, 0.0), Vec3::new(0.09, height + 0.18, 0.04));
    }
    bar(
        Vec3::new(0.0, height * 0.5 + 0.045, 0.0),
        Vec3::new(width, 0.09, 0.04),
    );
    bar(Vec3::new(0.0, 0.0, deep), Vec3::new(0.06, height, 0.07));
    for x in [-0.25, 0.25] {
        bar(
            Vec3::new(x * width, height * 0.17, deep),
            Vec3::new(width * 0.5, 0.03, 0.04),
        );
    }
    bar(
        Vec3::new(0.0, -height * 0.5 - 0.02, -0.06),
        Vec3::new(width + 0.3, 0.04, 0.34),
    );
    let mut handle = Surface::rounded(Vec3::new(0.02, 0.13, 0.02), 0.009, 3, 1.0);
    handle.transform(Mat4::from_translation(Vec3::new(0.0, -0.05, deep + 0.06)));
    Ok(vec![(paint, frame), (steel, handle)])
}

/// One side of a pair, hanging from the origin.
fn curtain(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let weave = glb.texture(&relief((128, 128), 2.0, weave_height))?;
    let linen = glb.material(json!({
        "name": "linen", "doubleSided": true,
        "normalTexture": { "index": weave, "scale": 0.5 },
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.72, 0.66, 0.56, 1.0], "metallicFactor": 0.0, "roughnessFactor": 1.0,
        },
    }));
    let (width, height) = (0.5, 2.3);
    let cloth = Surface::grid(160, 24, |across, up| {
        // Folds are regular at the top and wander on the way down.
        let turn = across * TAU * 7.0;
        let wander = (1.0 - up) * 0.9 * (turn * 0.37 + 1.0).sin();
        let depth = 0.035 + 0.02 * (1.0 - up);
        let position = Vec3::new(
            (across - 0.5) * width * (1.0 + 0.12 * (1.0 - up)),
            (up - 1.0) * height,
            depth * (turn + wander).sin() + 0.012 * (turn * 2.3 + up * 3.0).sin(),
        );
        (position, Vec2::new(across * 14.0, up * -23.0))
    });
    Ok(vec![(linen, cloth)])
}

fn rug(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let pattern = glb.texture(&rug_pattern())?;
    let pile = glb.texture(&relief((256, 384), 2.0, |x, y| {
        1.2 * tiled_noise((x, y), (256, 384), (128, 192), 5)
            + tiled_noise((x, y), (256, 384), (32, 48), 6)
    }))?;
    let wool = glb.material(json!({
        "name": "wool",
        "normalTexture": { "index": pile, "scale": 0.8 },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": pattern }, "metallicFactor": 0.0, "roughnessFactor": 1.0,
        },
    }));
    let size = Vec3::new(2.9, 0.02, 1.95);
    let mut carpet = Surface::rounded(size, 0.009, 3, 1.0);
    for (uv, position) in carpet.uvs.iter_mut().zip(&carpet.positions) {
        *uv = Vec2::new(position.z / size.z, position.x / size.x) + 0.5;
    }
    carpet.transform(Mat4::from_translation(Vec3::Y * size.y * 0.5));
    Ok(vec![(wool, carpet)])
}

// Furniture.

fn armchair(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let weave = glb.texture(&relief((128, 128), 2.0, weave_height))?;
    let mottled = glb.texture(&fabric_color([176.0, 128.0, 62.0]))?;
    let fabric = glb.material(json!({
        "name": "ochre fabric",
        "normalTexture": { "index": weave, "scale": 0.7 },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": mottled }, "metallicFactor": 0.0, "roughnessFactor": 0.95,
        },
    }));
    let wood = walnut(glb)?;
    let mut soft = Surface::default();
    let mut cushion = |center: Vec3, size: Vec3, radius: f32, tilt: f32, puff: f32| {
        let mut surface = Surface::rounded(size, radius, 6, 0.12);
        // Cushions are thicker at the middle.
        for position in &mut surface.positions {
            let from_center = *position / (size * 0.5);
            let middle =
                (1.0 - from_center.x.powi(2)).max(0.0) * (1.0 - from_center.z.powi(2)).max(0.0);
            position.y += position.y.signum() * puff * middle;
        }
        surface.smooth();
        surface.transform(Mat4::from_rotation_translation(
            Quat::from_rotation_x(tilt),
            center,
        ));
        soft.append(surface);
    };
    cushion(
        Vec3::new(0.0, 0.27, 0.0),
        Vec3::new(0.78, 0.17, 0.76),
        0.04,
        0.0,
        0.0,
    );
    cushion(
        Vec3::new(0.0, 0.42, 0.05),
        Vec3::new(0.58, 0.15, 0.66),
        0.06,
        -0.05,
        0.025,
    );
    // Lying down before it is turned up, so that it is puffy to the front.
    cushion(
        Vec3::new(0.0, 0.68, -0.30),
        Vec3::new(0.60, 0.20, 0.66),
        0.08,
        1.34,
        0.03,
    );
    for side in [-1.0, 1.0] {
        cushion(
            Vec3::new(side * 0.36, 0.42, 0.0),
            Vec3::new(0.13, 0.34, 0.78),
            0.055,
            0.0,
            0.0,
        );
    }
    let mut legs = Surface::default();
    for (x, z) in [(-0.32, -0.30), (0.32, -0.30), (-0.32, 0.30), (0.32, 0.30)] {
        let mut leg = Surface::lathe(&[(0.0, 0.0), (0.013, 0.0), (0.024, 0.2), (0.0, 0.2)], 16);
        let lean = Quat::from_rotation_z(x * 0.35) * Quat::from_rotation_x(-z * 0.35);
        leg.transform(Mat4::from_rotation_translation(
            lean,
            Vec3::new(x * 1.08, 0.0, z * 1.08),
        ));
        legs.append(leg);
    }
    Ok(vec![(fabric, soft), (wood, legs)])
}

/// Round, with a few things on it.
fn table(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let wood = walnut(glb)?;
    let black = glb.plain("black steel", [0.02, 0.02, 0.022], 0.38);
    let chrome = glb.material(json!({
        "name": "polished steel",
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.86, 0.85, 0.83, 1.0], "metallicFactor": 1.0, "roughnessFactor": 0.06,
        },
    }));
    let glaze = glb.plain("white glaze", [0.75, 0.73, 0.68], 0.12);
    let coffee = glb.plain("coffee", [0.035, 0.014, 0.006], 0.08);
    let cover = glb.plain("blue cover", [0.05, 0.12, 0.22], 0.5);
    let paper = glb.plain("paper", [0.78, 0.74, 0.64], 0.95);

    const TOP: f32 = 0.42;
    let mut top = Surface::lathe(
        &[
            (0.0, TOP - 0.03),
            (0.41, TOP - 0.03),
            (0.445, TOP - 0.012),
            (0.45, TOP - 0.005),
            (0.445, TOP),
            (0.0, TOP),
        ],
        96,
    );
    for (uv, position) in top.uvs.iter_mut().zip(&top.positions) {
        *uv = Vec2::new(position.x, position.z) / 0.9;
    }
    let mut legs = Surface::default();
    for leg in 0..3 {
        let (sin, cos) = (TAU * leg as f32 / 3.0 + 0.4).sin_cos();
        let out = Vec3::new(sin, 0.0, cos);
        legs.append(Surface::tube(
            &[
                out * 0.36 + Vec3::Y * 0.008,
                out * 0.24 + Vec3::Y * (TOP - 0.03),
            ],
            0.011,
            12,
        ));
    }
    let ring: Vec<Vec3> = (0..=48)
        .map(|i| {
            let (sin, cos) = (TAU * i as f32 / 48.0).sin_cos();
            Vec3::new(sin * 0.315, 0.16, cos * 0.315)
        })
        .collect();
    legs.append(Surface::tube(&ring, 0.007, 10));

    let mut ball = Surface::sphere(0.085);
    ball.transform(Mat4::from_translation(Vec3::new(-0.13, TOP + 0.085, -0.17)));
    let mut cup = Surface::lathe(
        &[
            (0.0, 0.002),
            (0.05, 0.002),
            (0.078, 0.014),
            (0.08, 0.018),
            (0.05, 0.012),
            (0.026, 0.012),
            (0.03, 0.02),
            (0.042, 0.05),
            (0.045, 0.078),
            (0.0425, 0.079),
            (0.039, 0.05),
            (0.0, 0.03),
        ],
        48,
    );
    let handle: Vec<Vec3> = (0..=12)
        .map(|i| {
            let (sin, cos) = (PI * i as f32 / 12.0).sin_cos();
            Vec3::new(0.04 + 0.024 * sin, 0.05 + 0.018 * cos, 0.0)
        })
        .collect();
    cup.append(Surface::tube(&handle, 0.0035, 10));
    let mut drink = Surface::lathe(&[(0.0405, 0.066), (0.0, 0.066)], 32);
    let on_table =
        Mat4::from_rotation_translation(Quat::from_rotation_y(0.9), Vec3::new(0.2, TOP, 0.14));
    cup.transform(on_table);
    drink.transform(on_table);

    let (mut covers, mut pages) = (Surface::default(), Surface::default());
    let place =
        Mat4::from_rotation_translation(Quat::from_rotation_y(0.5), Vec3::new(-0.13, TOP, 0.16));
    for (y, size) in [
        (0.0015, Vec3::new(0.16, 0.003, 0.23)),
        (0.0285, Vec3::new(0.16, 0.003, 0.23)),
    ] {
        let mut board = Surface::rounded(size, 0.0012, 2, 1.0);
        board.transform(place * Mat4::from_translation(Vec3::Y * y));
        covers.append(board);
    }
    let mut spine = Surface::rounded(Vec3::new(0.004, 0.03, 0.23), 0.0015, 2, 1.0);
    spine.transform(place * Mat4::from_translation(Vec3::new(-0.08, 0.015, 0.0)));
    covers.append(spine);
    let mut block = Surface::block(Vec3::new(0.15, 0.024, 0.22), Vec2::ONE, Vec3::X);
    block.transform(place * Mat4::from_translation(Vec3::Y * 0.015));
    pages.append(block);
    Ok(vec![
        (wood, top),
        (black, legs),
        (chrome, ball),
        (glaze, cup),
        (coffee, drink),
        (cover, covers),
        (paper, pages),
    ])
}

/// Low and wide, with a vase, a bowl and a few books on top.
fn sideboard(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let wood = walnut(glb)?;
    let brass = glb.material(json!({
        "name": "brass",
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.83, 0.62, 0.3, 1.0], "metallicFactor": 1.0, "roughnessFactor": 0.22,
        },
    }));
    let glaze = glb.plain("celadon glaze", [0.2, 0.36, 0.34], 0.1);
    let clay = glb.plain("clay", [0.52, 0.28, 0.17], 0.85);
    let size = Vec3::new(1.7, 0.5, 0.42);
    let bottom = 0.2;
    let top = bottom + size.y;
    let mut body = Surface::rounded(size, 0.006, 1, 0.9);
    body.transform(Mat4::from_translation(Vec3::Y * (bottom + size.y * 0.5)));
    let mut metal = Surface::default();
    let front = size.z * 0.5;
    for door in 0..3 {
        let x = (door as f32 - 1.0) * 0.555;
        let mut panel = Surface::rounded(Vec3::new(0.545, size.y - 0.05, 0.02), 0.004, 1, 0.9);
        // Each door is cut from another part of the plank.
        for uv in &mut panel.uvs {
            *uv += Vec2::new(0.31, 0.43) * (door as f32 + 1.0);
        }
        panel.transform(Mat4::from_translation(Vec3::new(
            x,
            bottom + size.y * 0.5,
            front + 0.004,
        )));
        body.append(panel);
        let mut knob = Surface::lathe(
            &[
                (0.0, 0.0),
                (0.006, 0.0),
                (0.006, 0.014),
                (0.014, 0.018),
                (0.014, 0.024),
                (0.0, 0.026),
            ],
            24,
        );
        let place = Vec3::new(x + 0.22, bottom + size.y * 0.62, front + 0.014);
        knob.transform(Mat4::from_rotation_translation(
            Quat::from_rotation_x(PI * 0.5),
            place,
        ));
        metal.append(knob);
    }
    for (x, z) in [(-0.74, -0.14), (0.74, -0.14), (-0.74, 0.14), (0.74, 0.14)] {
        let mut leg = Surface::lathe(
            &[(0.0, 0.0), (0.012, 0.0), (0.02, bottom), (0.0, bottom)],
            16,
        );
        leg.transform(Mat4::from_translation(Vec3::new(x, 0.0, z)));
        body.append(leg);
    }

    let mut vase = Surface::lathe(
        &smooth_profile(&[
            (0.0, 0.0),
            (0.05, 0.0),
            (0.095, 0.07),
            (0.115, 0.15),
            (0.09, 0.24),
            (0.045, 0.3),
            (0.035, 0.34),
            (0.05, 0.37),
            (0.046, 0.372),
            (0.03, 0.34),
            (0.0, 0.3),
        ]),
        64,
    );
    vase.transform(Mat4::from_translation(Vec3::new(-0.62, top, 0.0)));
    let mut bowl = Surface::lathe(
        &smooth_profile(&[
            (0.0, 0.0),
            (0.05, 0.0),
            (0.06, 0.012),
            (0.12, 0.045),
            (0.15, 0.09),
            (0.152, 0.094),
            (0.147, 0.092),
            (0.115, 0.05),
            (0.05, 0.022),
            (0.0, 0.018),
        ]),
        64,
    );
    bowl.transform(Mat4::from_translation(Vec3::new(0.52, top, 0.03)));
    metal.append(bowl);
    let mut pot = Surface::lathe(
        &smooth_profile(&[
            (0.0, 0.0),
            (0.045, 0.0),
            (0.075, 0.05),
            (0.07, 0.11),
            (0.05, 0.14),
            (0.046, 0.14),
            (0.0, 0.1),
        ]),
        48,
    );
    pot.transform(Mat4::from_translation(Vec3::new(-0.38, top, 0.06)));
    Ok(vec![
        (wood, body),
        (brass, metal),
        (glaze, vase),
        (clay, pot),
    ])
}

fn bookcase(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let wood = walnut(glb)?;
    let paper = glb.plain("paper", [0.75, 0.7, 0.58], 0.95);
    let covers = [
        [0.36, 0.07, 0.05],
        [0.06, 0.14, 0.22],
        [0.10, 0.20, 0.12],
        [0.55, 0.38, 0.14],
        [0.62, 0.57, 0.47],
        [0.09, 0.08, 0.08],
        [0.30, 0.16, 0.09],
    ]
    .map(|rgb| glb.plain("cover", rgb, 0.55));
    let glaze = glb.plain("white glaze", [0.72, 0.7, 0.66], 0.15);
    let size = Vec3::new(1.1, 2.1, 0.32);
    const SHELVES: u32 = 5;
    const BOARD: f32 = 0.024;
    let mut case = Surface::default();
    let mut board = |center: Vec3, size: Vec3| {
        let mut surface = Surface::rounded(size, 0.003, 1, 0.9);
        surface.transform(Mat4::from_translation(center));
        case.append(surface);
    };
    for side in [-1.0, 1.0] {
        board(
            Vec3::new(side * (size.x - BOARD) * 0.5, size.y * 0.5, 0.0),
            Vec3::new(BOARD, size.y, size.z),
        );
    }
    board(
        Vec3::new(0.0, size.y * 0.5, -size.z * 0.5 + 0.006),
        Vec3::new(size.x, size.y, 0.012),
    );
    let step = (size.y - 0.08 - BOARD) / SHELVES as f32;
    for shelf in 0..=SHELVES {
        let y = 0.08 + step * shelf as f32;
        board(
            Vec3::new(0.0, y + BOARD * 0.5, 0.0),
            Vec3::new(size.x - BOARD, BOARD, size.z),
        );
    }

    let mut books: [Surface; 7] = Default::default();
    let mut pages = Surface::default();
    let mut pots = Surface::default();
    let right = size.x * 0.5 - BOARD - 0.005;
    for shelf in 0..SHELVES {
        let floor = 0.08 + step * shelf as f32 + BOARD;
        let mut x = -right;
        for book in 0.. {
            let random = |salt: u32| -> f32 { noise(shelf * 101 + book, salt) };
            let thick = 0.018 + 0.03 * random(1);
            let tall = (0.2_f32 + 0.1 * random(2)).min(step - BOARD - 0.03);
            let deep = 0.15 + 0.06 * random(3);
            // Some shelves have room left for something else.
            let limit = right - 0.3 * f32::from(u8::from(shelf % 2 == 1));
            if x + thick > limit {
                break;
            }
            let front = size.z * 0.5 - 0.03 - 0.025 * random(5);
            let center = Vec3::new(x + thick * 0.5, floor + tall * 0.5, front - deep * 0.5);
            let mut cover = Surface::rounded(Vec3::new(thick, tall, deep), 0.003, 1, 1.0);
            cover.transform(Mat4::from_translation(center));
            books[(random(4) * 6.99) as usize].append(cover);
            let mut block = Surface::block(
                Vec3::new(thick - 0.006, 0.004, deep - 0.012),
                Vec2::ONE,
                Vec3::X,
            );
            block.transform(Mat4::from_translation(center + Vec3::Y * tall * 0.5));
            pages.append(block);
            // Now and then a gap, so that they do not look like a wall.
            x += thick + 0.0015 + if random(6) > 0.93 { 0.05 } else { 0.0 };
        }
        if shelf % 2 == 1 {
            let mut pot = Surface::lathe(
                &smooth_profile(&[
                    (0.0, 0.0),
                    (0.05, 0.0),
                    (0.085, 0.06),
                    (0.08, 0.13),
                    (0.04, 0.18),
                    (0.036, 0.18),
                    (0.0, 0.13),
                ]),
                48,
            );
            pot.transform(Mat4::from_translation(Vec3::new(right - 0.14, floor, 0.02)));
            pots.append(pot);
        }
    }
    let mut parts = vec![(wood, case), (paper, pages), (glaze, pots)];
    parts.extend(covers.into_iter().zip(books));
    Ok(parts)
}

/// A floor lamp. The scene puts its lights at 1.5 m, inside of the shade.
fn lamp(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let brass = glb.material(json!({
        "name": "brass",
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.8, 0.6, 0.3, 1.0], "metallicFactor": 1.0, "roughnessFactor": 0.28,
        },
    }));
    // The light behind the cloth, which is brightest next to the bulb.
    let glow = glb.texture(&RgbaImage::from_fn(4, 64, |_, y| {
        let from_bulb = (y as f32 / 63.0 - 0.55).abs() / 0.55;
        color([255.0, 200.0, 138.0], 1.0 - 0.55 * from_bulb * from_bulb)
    }))?;
    let cloth = glb.material(json!({
        "name": "shade", "doubleSided": true, "emissiveFactor": [1.0, 1.0, 1.0],
        "emissiveTexture": { "index": glow },
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.8, 0.7, 0.55, 1.0], "metallicFactor": 0.0, "roughnessFactor": 1.0,
        },
    }));
    let mut stand = Surface::lathe(
        &[
            (0.0, 0.0),
            (0.14, 0.0),
            (0.14, 0.012),
            (0.13, 0.02),
            (0.012, 0.024),
            (0.009, 0.04),
            (0.009, 1.42),
            (0.0, 1.42),
        ],
        48,
    );
    for y in [0.7, 1.4] {
        let mut ring = Surface::sphere(0.016);
        ring.transform(Mat4::from_translation(Vec3::Y * y));
        stand.append(ring);
    }
    let mut shade = Surface::lathe(&[(0.21, 1.36), (0.15, 1.68)], 64);
    // One texture from top to bottom, without its edges, which repeat.
    for (uv, position) in shade.uvs.iter_mut().zip(&shade.positions) {
        uv.y = 0.02 + 0.96 * (1.68 - position.y) / 0.32;
    }
    Ok(vec![(brass, stand), (cloth, shade)])
}

/// Hangs by its center, on a wall behind it.
fn painting(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let picture = glb.texture(&landscape())?;
    let canvas = glb.material(json!({
        "name": "canvas",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": picture }, "metallicFactor": 0.0, "roughnessFactor": 0.7,
        },
    }));
    let black = glb.plain("black wood", [0.03, 0.025, 0.022], 0.35);
    let white = glb.plain("mount", [0.8, 0.79, 0.75], 0.95);
    let (width, height, border) = (1.15, 0.8, 0.028);
    let mut frame = Surface::default();
    for side in [-1.0, 1.0] {
        let mut upright = Surface::rounded(Vec3::new(border, height, 0.035), 0.003, 2, 1.0);
        upright.transform(Mat4::from_translation(Vec3::new(
            side * (width - border) * 0.5,
            0.0,
            0.0175,
        )));
        frame.append(upright);
        let mut level = Surface::rounded(Vec3::new(width, border, 0.035), 0.003, 2, 1.0);
        level.transform(Mat4::from_translation(Vec3::new(
            0.0,
            side * (height - border) * 0.5,
            0.0175,
        )));
        frame.append(level);
    }
    let flat = |width: f32, height: f32, z: f32| {
        Surface::grid(1, 1, move |s, t| {
            let position = Vec3::new((s - 0.5) * width, (t - 0.5) * height, z);
            (position, Vec2::new(s, 1.0 - t))
        })
    };
    Ok(vec![
        (black, frame),
        (white, flat(width - border, height - border, 0.012)),
        (canvas, flat(width - 0.2, height - 0.2, 0.014)),
    ])
}

fn plant(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let clay = glb.plain("white clay", [0.6, 0.57, 0.52], 0.7);
    let soil = glb.plain("soil", [0.05, 0.032, 0.022], 1.0);
    let stem = glb.plain("stem", [0.12, 0.17, 0.05], 0.6);
    let veins = glb.texture(&leaf_color())?;
    let green = glb.material(json!({
        "name": "leaf", "doubleSided": true,
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": veins }, "metallicFactor": 0.0, "roughnessFactor": 0.38,
        },
    }));
    let pot = Surface::lathe(
        &[
            (0.0, 0.0),
            (0.12, 0.0),
            (0.13, 0.01),
            (0.17, 0.3),
            (0.17, 0.31),
            (0.155, 0.31),
            (0.15, 0.27),
            (0.0, 0.27),
        ],
        64,
    );
    let earth = Surface::lathe(&[(0.151, 0.275), (0.08, 0.283), (0.0, 0.285)], 32);
    let (mut stems, mut leaves) = (Surface::default(), Surface::default());
    const LEAVES: u32 = 17;
    for leaf in 0..LEAVES {
        let random = |salt: u32| noise(leaf, salt + 40);
        let turn = leaf as f32 * 2.4 + 0.5 * random(0);
        // The first ones are the oldest: lower and farther out.
        let age = 1.0 - leaf as f32 / LEAVES as f32;
        let out = Vec3::new(turn.sin(), 0.0, turn.cos());
        let height = 0.62 + 0.75 * (1.0 - age) + 0.12 * random(1);
        let reach = 0.14 + 0.24 * age + 0.06 * random(2);
        let base = Vec3::Y * 0.27 + out * 0.03;
        let bend = |t: f32| base + Vec3::Y * (height - 0.27) * t + out * reach * t * t;
        let path: Vec<Vec3> = (0..=10).map(|i| bend(i as f32 / 10.0)).collect();
        stems.append(Surface::tube(&path, 0.005, 8));

        let length = 0.26 + 0.12 * random(3);
        let width = length * 0.62;
        let droop = 0.5 + 0.9 * age + 0.3 * random(4);
        let mut blade = Surface::grid(12, 16, |across, along| {
            let side = across * 2.0 - 1.0;
            // Wide near the stem, with a pointed tip.
            let half = width * 0.5 * (along.powf(0.55) * (1.0 - along).powf(0.75) * 1.9).max(0.0);
            let fold =
                0.22 * half * side.abs() + 0.012 * (along * 19.0 + side * 2.0).sin() * side.abs();
            let angle = droop * along;
            let position = Vec3::new(
                side * half,
                fold - length * along * angle.sin() * 0.7,
                length * along * angle.cos(),
            );
            (position, Vec2::new(across, along))
        });
        let tilt =
            Quat::from_rotation_y(turn + 0.5 * (random(5) - 0.5)) * Quat::from_rotation_x(-0.25);
        blade.transform(Mat4::from_rotation_translation(tilt, bend(1.0)));
        leaves.append(blade);
    }
    Ok(vec![
        (clay, pot),
        (soil, earth),
        (stem, stems),
        (green, leaves),
    ])
}

/// The dark wood of all the furniture. One texture covers 0.9 m.
fn walnut(glb: &mut Glb) -> Result<usize, Box<dyn Error>> {
    let colors = glb.texture(&RgbaImage::from_fn(512, 512, |x, y| {
        color(
            [112.0, 77.0, 52.0],
            0.55 + 0.75 * wood_grain((x, y), (512, 512), 3),
        )
    }))?;
    Ok(glb.material(json!({
        "name": "walnut",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": colors }, "metallicFactor": 0.0, "roughnessFactor": 0.36,
        },
    })))
}

// Shapes.

impl Surface {
    pub fn append(&mut self, other: Self) {
        let base = self.positions.len() as u16;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uvs.extend(other.uvs);
        self.indices
            .extend(other.indices.into_iter().map(|index| base + index));
    }

    /// Moves and turns; `matrix` may not mirror or change the proportions.
    pub fn transform(&mut self, matrix: Mat4) {
        for position in &mut self.positions {
            *position = matrix.transform_point3(*position);
        }
        for normal in &mut self.normals {
            *normal = matrix.transform_vector3(*normal).normalize_or(Vec3::Y);
        }
    }

    /// Works out the normals again, joining vertices at the same place.
    pub fn smooth(&mut self) {
        let mut sums = std::collections::HashMap::new();
        let place = |p: Vec3| (p * 1e5).round().as_ivec3();
        for triangle in self.indices.as_chunks::<3>().0 {
            let area = self.area(*triangle);
            for &index in triangle {
                *sums
                    .entry(place(self.positions[usize::from(index)]))
                    .or_insert(Vec3::ZERO) += area;
            }
        }
        for (normal, position) in self.normals.iter_mut().zip(&self.positions) {
            if let Some(sum) = sums.get(&place(*position)) {
                *normal = sum.normalize_or(*normal);
            }
        }
    }

    /// A box with sharp edges. The texture covers `tile` meters and its `u`
    /// follows `along`, on the faces that contain it.
    pub fn block(size: Vec3, tile: Vec2, along: Vec3) -> Self {
        let mut surface = Self::default();
        for axis in Vec3::AXES {
            for normal in [axis, -axis] {
                let u = if normal.dot(along).abs() > 0.5 {
                    along.any_orthonormal_vector().abs()
                } else {
                    along
                };
                let v = normal.cross(u);
                let half = |direction: Vec3| direction * size * 0.5;
                let corners = [-u - v, u - v, u + v, v - u].map(|corner| half(normal + corner));
                let first = surface.uvs.len();
                surface.quad(corners, [normal; 4]);
                for (uv, corner) in surface.uvs[first..].iter_mut().zip(corners) {
                    *uv = Vec2::new(corner.dot(u), -corner.dot(v)) / tile;
                }
            }
        }
        surface
    }

    /// A box with round edges. Its texture covers `tile` meters, with `u` along
    /// the longest side.
    pub fn rounded(size: Vec3, radius: f32, steps: u16, tile: f32) -> Self {
        let mut surface = Self::default();
        let inner = size * 0.5 - radius;
        let longest = if size.x >= size.y && size.x >= size.z {
            Vec3::X
        } else if size.y >= size.z {
            Vec3::Y
        } else {
            Vec3::Z
        };
        // Vertices along a side: a quarter turn at each end and, on cushions,
        // some between them.
        let middle = steps / 2;
        let cells = steps * 2 + middle + 1;
        let place = |t: f32, inner: f32| {
            let cell = (t * f32::from(cells)).round() as u16;
            let turn = |i: u16| (f32::from(i) / f32::from(steps) * PI * 0.25).tan() * radius;
            if cell <= steps {
                -inner - turn(steps - cell)
            } else if cell >= cells - steps {
                inner + turn(cell - (cells - steps))
            } else {
                inner * (2.0 * f32::from(cell - steps) / f32::from(middle + 1) - 1.0)
            }
        };
        for axis in Vec3::AXES {
            for normal in [axis, -axis] {
                let u = normal.any_orthonormal_vector();
                let v = normal.cross(u);
                let mut round = Vec::new();
                let mut face = Self::grid(cells, cells, |s, t| {
                    let on_face = u * place(s, inner.dot(u.abs()))
                        + v * place(t, inner.dot(v.abs()))
                        + normal * size.dot(normal.abs()) * 0.5;
                    let core = on_face.clamp(-inner, inner);
                    let position = core + (on_face - core).normalize_or(normal) * radius;
                    let across = normal.cross(longest);
                    let (a, b) = if across.length_squared() < 0.5 {
                        (u, v)
                    } else {
                        (longest, across)
                    };
                    (
                        position,
                        Vec2::new(position.dot(a), -position.dot(b)) / tile,
                    )
                });
                for position in &face.positions {
                    let core = position.clamp(-inner, inner);
                    round.push((*position - core).normalize_or(normal));
                }
                face.normals = round;
                surface.append(face);
            }
        }
        surface
    }

    pub fn sphere(radius: f32) -> Self {
        let mut surface = Self::grid(64, 32, |s, t| {
            let (sin, cos) = (s * TAU).sin_cos();
            let (up, level) = ((t - 0.5) * PI).sin_cos();
            (
                Vec3::new(sin * level, up, cos * level) * radius,
                Vec2::new(s, 1.0 - t),
            )
        });
        for (normal, position) in surface.normals.iter_mut().zip(&surface.positions) {
            *normal = position.normalize_or(Vec3::Y);
        }
        surface
    }

    /// Turns a line of `(radius, height)` around `+Y`. Going up along the line,
    /// the outside is away from the axis. Corners of more than 40 degrees stay
    /// sharp.
    pub fn lathe(profile: &[(f32, f32)], sides: u16) -> Self {
        let mut surface = Self::default();
        let points: Vec<Vec2> = profile.iter().map(|&point| point.into()).collect();
        let normals: Vec<Vec2> = points
            .windows(2)
            .map(|pair| {
                let along = (pair[1] - pair[0]).normalize_or(Vec2::Y);
                Vec2::new(along.y, -along.x)
            })
            .collect();
        for (index, pair) in points.windows(2).enumerate() {
            let own = normals[index];
            let shared = |other: Option<&Vec2>| match other {
                Some(other) if own.dot(*other) > 40_f32.to_radians().cos() => {
                    (own + *other).normalize()
                }
                _ => own,
            };
            let ends = [
                shared(index.checked_sub(1).map(|before| &normals[before])),
                shared(normals.get(index + 1)),
            ];
            let around = |point: Vec2, turn: f32| {
                let (sin, cos) = turn.sin_cos();
                Vec3::new(sin * point.x, point.y, cos * point.x)
            };
            let mut ring = Self::grid(sides, 1, |s, t| {
                let point = if t < 0.5 { pair[0] } else { pair[1] };
                (around(point, s * TAU), Vec2::new(s * 4.0, -point.y * 4.0))
            });
            ring.normals = [0, 1]
                .into_iter()
                .flat_map(|end| (0..=sides).map(move |side| (end, side)))
                .map(|(end, side)| around(ends[end], f32::from(side) / f32::from(sides) * TAU))
                .collect();
            surface.append(ring);
        }
        surface
    }

    /// A round bar along `path`, open at the ends.
    pub fn tube(path: &[Vec3], radius: f32, sides: u16) -> Self {
        let along = |i: usize| {
            let after = path[(i + 1).min(path.len() - 1)];
            (after - path[i.saturating_sub(1)]).normalize_or(Vec3::Y)
        };
        let axis = along(0);
        let mut turned = Mat3::from_cols(axis.any_orthonormal_vector(), axis, Vec3::ZERO);
        turned.z_axis = turned.x_axis.cross(axis);
        let mut frames = Vec::with_capacity(path.len());
        for i in 0..path.len() {
            // The least turn from one point to the next, so that it does not twist.
            let turn = Quat::from_rotation_arc(turned.y_axis, along(i));
            turned = Mat3::from_quat(turn) * turned;
            frames.push(turned);
        }
        let rows = (path.len() - 1) as u16;
        Self::grid(sides, rows, |s, t| {
            let i = (t * f32::from(rows)).round() as usize;
            let (sin, cos) = (s * TAU).sin_cos();
            let out = frames[i].x_axis * cos - frames[i].z_axis * sin;
            (path[i] + out * radius, Vec2::new(s, t))
        })
    }
}

/// More points between those of `line`, on a curve through all of them.
fn smooth_profile(line: &[(f32, f32)]) -> Vec<(f32, f32)> {
    const STEPS: usize = 4;
    let point = |i: isize| -> Vec2 { line[i.clamp(0, line.len() as isize - 1) as usize].into() };
    let mut curve = Vec::new();
    for i in 0..line.len() as isize - 1 {
        let [a, b, c, d] = [point(i - 1), point(i), point(i + 1), point(i + 2)];
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
            let smooth = (b * 2.0
                + (c - a) * t
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
                + (b * 3.0 - a - c * 3.0 + d) * t * t * t)
                * 0.5;
            curve.push((smooth.x.max(0.0), smooth.y));
        }
    }
    curve.extend(line.last());
    curve
}

// Textures.

/// Noise that changes smoothly over a grid of `cells`, and repeats at the edges
/// of an image of this `size`.
fn tiled_noise((x, y): (u32, u32), size: (u32, u32), cells: (u32, u32), salt: u32) -> f32 {
    let (u, v) = (
        x as f32 / size.0 as f32 * cells.0 as f32,
        y as f32 / size.1 as f32 * cells.1 as f32,
    );
    let at =
        |column: u32, row: u32| noise(column % cells.0 + salt * 1009, row % cells.1 + salt * 31);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (column, row) = (u as u32, v as u32);
    let (tx, ty) = (ease(u.fract()), ease(v.fract()));
    let top = at(column, row) * (1.0 - tx) + at(column + 1, row) * tx;
    let bottom = at(column, row + 1) * (1.0 - tx) + at(column + 1, row + 1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Dark and light lines along `u`, from 0 to 1.
fn wood_grain(at: (u32, u32), size: (u32, u32), salt: u32) -> f32 {
    let wave =
        tiled_noise(at, size, (3, 5), salt) + 0.35 * tiled_noise(at, size, (6, 14), salt + 1);
    let v = at.1 as f32 / size.1 as f32;
    let rings = 0.5 + 0.5 * ((wave * 1.6 + v * 11.0) * TAU).sin();
    let fibers = tiled_noise(at, size, (10, size.1 / 3), salt + 2);
    let tone = tiled_noise(at, size, (2, 7), salt + 3);
    0.3 * rings.powf(1.6) + 0.35 * fibers + 0.35 * tone
}

/// A normal map from heights in pixels. `+X` is towards `+u` and `+Y` towards
/// the top of the image.
fn relief((width, height): (u32, u32), strength: f32, at: impl Fn(u32, u32) -> f32) -> RgbaImage {
    let heights: Vec<f32> = (0..width * height)
        .map(|i| at(i % width, i / width))
        .collect();
    let height_at = |x: u32, y: u32| heights[((y % height) * width + x % width) as usize];
    RgbaImage::from_fn(width, height, |x, y| {
        let right = (height_at(x + 1, y) - height_at(x + width - 1, y)) * 0.5;
        let down = (height_at(x, y + 1) - height_at(x, y + height - 1)) * 0.5;
        let normal = Vec3::new(-right * strength, down * strength, 1.0).normalize();
        let [r, g, b] = normal.to_array().map(|c| (c * 127.5 + 127.5).round() as u8);
        Rgba([r, g, b, 255])
    })
}

/// Pixels of the floor textures, which hold 8 rows of boards over 2 m by 1 m.
const BOARDS: (u32, u32) = (1024, 512);
const BOARD_ROWS: u32 = 8;

/// The board of a pixel, and how many pixels it is from the nearest gap.
fn board_at(x: u32, y: u32) -> (u32, f32) {
    let (width, height) = (BOARDS.0, BOARDS.1 / BOARD_ROWS);
    let row = y / height;
    let shifted = x + (noise(row, 77) * width as f32) as u32;
    // Two boards per row, of different lengths.
    let x = shifted % width;
    let cut = width / 3 + (noise(row, 78) * width as f32 / 4.0) as u32;
    let (first, last, board) = if x < cut {
        (0, cut, 0)
    } else {
        (cut, width, 1)
    };
    let across = y % height;
    let edge = (x - first)
        .min(last - 1 - x)
        .min(across.min(height - 1 - across));
    (row * 2 + board, edge as f32)
}

fn boards_color() -> RgbaImage {
    RgbaImage::from_fn(BOARDS.0, BOARDS.1, |x, y| {
        let (board, edge) = board_at(x, y);
        // Each board comes from another place of the tree.
        let shifted = (x + board * 317, y + board * 131);
        let grain = wood_grain(shifted, BOARDS, 11);
        let tone = 0.82 + 0.3 * noise(board, 9);
        let gap = 0.35 + 0.65 * (edge / 1.5).min(1.0);
        color([184.0, 134.0, 86.0], (0.72 + 0.45 * grain) * tone * gap)
    })
}

fn boards_height(x: u32, y: u32) -> f32 {
    let (board, edge) = board_at(x, y);
    let bevel = (edge / 3.0).min(1.0);
    bevel * (2.0 - bevel) + 0.35 * wood_grain((x + board * 317, y + board * 131), BOARDS, 11)
}

/// Roughness in green: varnish worn in places.
fn boards_roughness() -> RgbaImage {
    RgbaImage::from_fn(BOARDS.0, BOARDS.1, |x, y| {
        let (_, edge) = board_at(x, y);
        let wear = tiled_noise((x, y), BOARDS, (8, 4), 21) * 0.6
            + tiled_noise((x, y), BOARDS, (32, 16), 22) * 0.4;
        let roughness = if edge < 1.0 { 0.8 } else { 0.2 + 0.16 * wear };
        Rgba([255, (roughness * 255.0) as u8, 0, 255])
    })
}

/// Marks of the trowel.
fn plaster_height(x: u32, y: u32) -> f32 {
    let size = (512, 512);
    4.0 * tiled_noise((x, y), size, (12, 12), 31)
        + 2.0 * tiled_noise((x, y), size, (40, 32), 32)
        + 0.8 * tiled_noise((x, y), size, (120, 120), 33)
}

/// Threads that go over and under each other.
fn weave_height(x: u32, y: u32) -> f32 {
    const THREAD: u32 = 8;
    let round = |at: u32| ((at % THREAD) as f32 / THREAD as f32 * PI).sin();
    let over = (x / THREAD + y / THREAD).is_multiple_of(2);
    let thread = if over {
        round(y) * (0.6 + 0.4 * round(x))
    } else {
        round(x) * (0.6 + 0.4 * round(y))
    };
    1.6 * thread + 0.8 * noise(x, y)
}

fn fabric_color(rgb: [f32; 3]) -> RgbaImage {
    let size = (256, 256);
    RgbaImage::from_fn(size.0, size.1, |x, y| {
        let mottle = tiled_noise((x, y), size, (64, 64), 51);
        color(rgb, 0.78 + 0.3 * mottle + 0.12 * noise(x, y))
    })
}

/// Bands around a field of diamonds.
fn rug_pattern() -> RgbaImage {
    let (width, height) = (512, 768);
    RgbaImage::from_fn(width, height, |x, y| {
        let edge = x.min(width - 1 - x).min(y.min(height - 1 - y));
        let cream = [205.0, 190.0, 160.0];
        let red = [122.0, 44.0, 34.0];
        let blue = [38.0, 52.0, 74.0];
        let diamond = |cell: i32| {
            let (dx, dy) = (
                (x as i32 - 256).rem_euclid(cell) - cell / 2,
                (y as i32 - 384).rem_euclid(cell) - cell / 2,
            );
            (dx.abs() + dy.abs()) as f32 / (cell / 2) as f32
        };
        let rgb = match edge {
            0..10 => blue,
            10..16 => cream,
            16..58 if diamond(42) < 0.62 => cream,
            16..58 => red,
            58..64 => cream,
            64..72 => blue,
            _ => match diamond(110) {
                d if d < 0.22 => red,
                d if d < 0.34 => cream,
                d if (0.72..0.84).contains(&d) => cream,
                _ => blue,
            },
        };
        let wool = 0.82
            + 0.2 * noise(x / 2, y / 2)
            + 0.12 * tiled_noise((x, y), (width, height), (10, 16), 61);
        color(rgb, wool)
    })
}

/// Hills in the mist under a pale sun.
fn landscape() -> RgbaImage {
    let (width, height) = (512_u32, 324_u32);
    RgbaImage::from_fn(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let mut rgb = Vec3::new(226.0, 190.0, 142.0).lerp(Vec3::new(238.0, 222.0, 190.0), v * 1.4);
        let from_sun = Vec2::new((u - 0.68) * 1.58, v - 0.3).length();
        if from_sun < 0.085 {
            rgb = Vec3::new(214.0, 92.0, 50.0);
        }
        for hill in 0..4 {
            let layer = hill as f32;
            let wave = (u * (4.0 + layer * 1.7) + layer * 2.1).sin() * 0.06
                + (u * (11.0 + layer * 3.0) + layer).sin() * 0.018;
            if v > 0.48 + layer * 0.13 + wave {
                rgb = Vec3::new(150.0, 158.0, 146.0).lerp(Vec3::new(24.0, 46.0, 52.0), layer / 3.0);
            }
        }
        color(
            rgb.to_array(),
            0.92 + 0.12 * tiled_noise((x, y), (width, height), (90, 60), 71),
        )
    })
}

fn leaf_color() -> RgbaImage {
    RgbaImage::from_fn(128, 256, |x, y| {
        let side = (x as f32 / 128.0 * 2.0 - 1.0).abs();
        let along = y as f32 / 256.0;
        let rib = ((along * 11.0 - side * 1.6).fract() - 0.5).abs() < 0.05;
        let shade = if side < 0.03 {
            1.5
        } else if rib {
            1.22
        } else {
            0.92 + 0.16 * side
        };
        color([44.0, 88.0, 40.0], shade)
    })
}
