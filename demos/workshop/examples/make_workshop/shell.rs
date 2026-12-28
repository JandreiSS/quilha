//! The building: two rooms with a door between them. In meters of the scene,
//! where the floor of the workshop is centered at the origin.

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, TAU};

use quilha_engine::glam::{Mat4, Quat, Vec2, Vec3};
use serde_json::json;

use super::Parts;
use super::glb::textures::{plaster_height, relief};
use super::glb::{Glb, Surface};
use super::materials::{
    BRICKS, Boards, GRAIN, SLAB, Wood, bricks, concrete, metal, painted_bricks, wood, world_uv,
};

/// The inside of both rooms and of the wall between them.
const INSIDE: [Vec3; 2] = [Vec3::new(-3.5, 0.0, -3.0), Vec3::new(6.8, 3.0, 3.0)];
/// Thick enough for the light baked on one side not to reach the other.
const WALL: f32 = 0.3;
/// The wall between the rooms, along X.
const PARTITION: [f32; 2] = [3.5, 3.8];
/// What is left free for the door, along Z, and its height.
const DOORWAY: [f32; 2] = [-1.45, -0.5];
const DOORWAY_TOP: f32 = 2.1;
/// Of the wood around the doorway, which is inside of the wall.
const LINING: f32 = 0.02;
/// Hole in the wall at `-X`: center along Z, bottom, width and height.
const WINDOW: (f32, f32, f32, f32) = (-1.4, 0.9, 1.6, 1.4);
/// The platform, which has steps at `+X` and a ramp at `-Z`.
const PLATFORM: [Vec3; 2] = [Vec3::new(-3.5, 0.0, 1.6), Vec3::new(0.5, 0.6, 3.0)];
/// The ramp: its sides along X and where it starts along Z.
const RAMP: [f32; 2] = [-3.5, -2.3];
const RAMP_START: f32 = -0.05;
/// Where the wall changes color, after 16 rows of bricks.
const DADO: f32 = 1.232;

const PLANK: f32 = 0.04;

/// Everything of the building that stops things, besides the platform.
pub fn shell(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let floor = concrete(glb)?;
    let bare = bricks(glb)?;
    let [white, green] = painted_bricks(
        glb,
        [
            ("white painted bricks", [0.86, 0.83, 0.76], 0.62),
            ("green painted bricks", [0.17, 0.27, 0.235], 0.42),
        ],
    )?;
    let trowel = glb.texture(&relief((512, 512), 1.0, plaster_height))?;
    let plaster = glb.material(json!({
        "name": "plaster",
        "normalTexture": { "index": trowel, "scale": 0.14 },
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.74, 0.72, 0.67, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.93,
        },
    }));
    let dark = wood(
        glb,
        &Wood {
            name: "dark beams",
            rgb: [92.0, 66.0, 46.0],
            contrast: 0.7,
            roughness: 0.7,
            worn: 0.4,
            salt: 320,
        },
    )?;
    let trim = glb.plain("trim", TRIM, 0.45);

    let [min, max] = INSIDE;
    let mut slab = block(
        Vec3::new(min.x - WALL, -0.2, min.z - WALL),
        Vec3::new(max.x + WALL, 0.0, max.z + WALL),
    );
    world_uv(&mut slab, Vec2::splat(SLAB));
    let mut ceiling = block(
        Vec3::new(min.x - WALL, max.y, min.z - WALL),
        Vec3::new(max.x + WALL, max.y + WALL, max.z + WALL),
    );
    world_uv(&mut ceiling, Vec2::splat(1.5));

    // The wall of the window goes past the others and closes the corners.
    let (z, bottom, width, height) = WINDOW;
    let (left, right) = (z - width * 0.5, z + width * 0.5);
    let mut window_wall = Surface::default();
    let depth = max.z + WALL;
    for (low, high, from, to) in [
        (0.0, max.y, -depth, left),
        (0.0, max.y, right, depth),
        (0.0, bottom, left, right),
        (bottom + height, max.y, left, right),
    ] {
        window_wall.append(block(
            Vec3::new(min.x - WALL, low, from),
            Vec3::new(min.x, high, to),
        ));
    }
    world_uv(&mut window_wall, BRICKS);

    let [hole_from, hole_to] = [DOORWAY[0] - LINING, DOORWAY[1] + LINING];
    let mut painted = [Surface::default(), Surface::default()];
    for (paint, low, high) in [(0, DADO, max.y), (1, 0.0, DADO)] {
        let mut wall = |x: [f32; 2], z: [f32; 2], low: f32| {
            painted[paint].append(block(
                Vec3::new(x[0], low, z[0]),
                Vec3::new(x[1], high, z[1]),
            ));
        };
        wall([min.x, max.x + WALL], [-depth, min.z], low);
        wall([min.x, max.x + WALL], [max.z, depth], low);
        wall([max.x, max.x + WALL], [min.z, max.z], low);
        wall(PARTITION, [min.z, hole_from], low);
        wall(PARTITION, [hole_to, max.z], low);
        if paint == 0 {
            wall(PARTITION, [hole_from, hole_to], DOORWAY_TOP + LINING);
        }
    }
    let [mut upper, mut lower] = painted;
    world_uv(&mut upper, BRICKS);
    world_uv(&mut lower, BRICKS);

    let mut lining = Surface::default();
    for (low, high, from, to) in [
        (0.0, DOORWAY_TOP + LINING, hole_from, DOORWAY[0]),
        (0.0, DOORWAY_TOP + LINING, DOORWAY[1], hole_to),
        (DOORWAY_TOP, DOORWAY_TOP + LINING, DOORWAY[0], DOORWAY[1]),
    ] {
        lining.append(block(
            Vec3::new(PARTITION[0], low, from),
            Vec3::new(PARTITION[1], high, to),
        ));
    }

    let mut beams = Boards::default();
    for x in BEAMS {
        let size = Vec3::new(0.14, 0.2, max.z - min.z);
        beams.shaped(
            Mat4::from_translation(Vec3::new(x, max.y - size.y * 0.5 + 0.005, 0.0)),
            size,
            0.008,
        );
    }
    // Where the figure stands.
    let mut base = Boards::default();
    base.shaped(
        Mat4::from_translation(Vec3::new(2.2, 0.07, -2.2)),
        Vec3::new(0.9, 0.16, 0.9),
        0.012,
    );
    beams.surface.append(base.surface);
    Ok(vec![
        (floor, slab),
        (plaster, ceiling),
        (bare, window_wall),
        (white, upper),
        (green, lower),
        (trim, lining),
        (dark, beams.surface),
    ])
}

/// Where the beams of the ceiling are, along X. The lamps hang from them.
const BEAMS: [f32; 4] = [-2.6, -0.4, 2.0, 5.3];
const TRIM: [f32; 3] = [0.07, 0.115, 0.10];
const PLANKS: Wood = Wood {
    name: "worn planks",
    rgb: [176.0, 142.0, 102.0],
    contrast: 0.75,
    roughness: 0.62,
    worn: 0.35,
    salt: 300,
};

/// The platform with its steps and its ramp, all of planks. It is only seen: the
/// thousands of triangles of its worn edges would take milliseconds to walk on,
/// so what stops things there are boxes of the scene. Their tops are flat and at
/// the exact height.
pub fn platform(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let material = wood(glb, &PLANKS)?;
    let [min, max] = PLATFORM;
    let mut planks = Boards::default();
    // Each floor: from where to where along X, height, and rows of planks.
    let depth = max.z - min.z;
    const ROWS: usize = 10;
    let wide = depth / ROWS as f32;
    for row in 0..ROWS {
        // The planks of a row meet at another place than those next to them.
        let cut = [-1.7, -0.9, -2.4][row % 3];
        for (from, to) in [(min.x, cut), (cut, max.x)] {
            planks.add(
                Vec3::new(
                    (from + to) * 0.5,
                    max.y - PLANK * 0.5,
                    min.z + wide * (row as f32 + 0.5),
                ),
                Vec3::new(to - from, PLANK, wide),
            );
        }
    }
    for (x, top) in [(0.5, 0.4), (0.8, 0.2)] {
        for half in [0.075, 0.225] {
            planks.add(
                Vec3::new(x + half, top - PLANK * 0.5, min.z + depth * 0.5),
                Vec3::new(0.15, PLANK, depth),
            );
        }
    }
    // Under the planks: what closes the front of each floor and its side.
    const BACK: f32 = 0.015;
    for (from, to, top) in [(RAMP[1] - 0.1, 0.5, 0.6), (0.5, 0.8, 0.4), (0.8, 1.1, 0.2)] {
        let top: f32 = top - PLANK;
        let rows = (top / 0.17).round().max(1.0);
        let high = top / rows;
        for row in 0..rows as usize {
            let y = high * (row as f32 + 0.5);
            planks.add(
                Vec3::new((from + to - BACK) * 0.5, y, min.z + BACK + 0.0125),
                Vec3::new(to - from - BACK, high, 0.025),
            );
            planks.add(
                Vec3::new(to - BACK - 0.0125, y, min.z + depth * 0.5 + BACK),
                Vec3::new(0.025, high, depth - 2.0 * BACK),
            );
        }
    }
    // The ramp: planks across it, whose tops are on the line from the floor to
    // the platform.
    let (rise, run) = (max.y, min.z - RAMP_START);
    let slope = f32::atan2(rise, run);
    let turn = Quat::from_rotation_x(-slope);
    let start = Vec3::new((RAMP[0] + RAMP[1]) * 0.5, 0.0, RAMP_START);
    let length = rise.hypot(run);
    const SLATS: usize = 12;
    let wide = length / SLATS as f32;
    for slat in 0..SLATS {
        let along = Vec3::new(0.0, -0.015, wide * (slat as f32 + 0.5));
        planks.turned(
            Mat4::from_rotation_translation(turn, start + turn * along),
            Vec3::new(RAMP[1] - RAMP[0], 0.03, wide),
        );
    }
    let mut surface = planks.surface;
    // Its open side.
    let side = |along: f32, y: f32| Vec3::new(RAMP[1] - 0.008, y, along);
    let corners = [
        side(min.z + 0.02, 0.0),
        side(RAMP_START + 0.05, 0.0),
        side(min.z + 0.02, rise - 0.02),
        side(min.z + 0.02, rise - 0.02),
    ];
    let first = surface.uvs.len();
    surface.quad(corners, [Vec3::X; 4]);
    for (uv, at) in surface.uvs[first..].iter_mut().zip(corners) {
        *uv = Vec2::new(-at.z, -at.y) / GRAIN;
    }
    Ok(vec![(material, surface)])
}

/// What sticks out a little from the building: nothing stops at it.
pub fn details(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let trim = glb.plain("trim", TRIM, 0.45);
    let steel = metal(glb, "worn steel", [0.5, 0.48, 0.45], 0.42);
    let rubber = glb.plain("rubber", [0.022, 0.022, 0.022], 0.85);
    let plastic = glb.plain("ivory plastic", [0.72, 0.68, 0.56], 0.35);
    let dial = glb.plain("dial", [0.82, 0.8, 0.74], 0.5);

    let mut casing = Surface::default();
    let [from, to] = DOORWAY;
    const WIDE: f32 = 0.085;
    for x in PARTITION {
        let mut bar = |y: [f32; 2], z: [f32; 2]| {
            let (low, high) = (Vec3::new(x, y[0], z[0]), Vec3::new(x, y[1], z[1]));
            let size = high - low + Vec3::X * 0.036;
            put(&mut casing, (low + high) * 0.5, size, 0.005);
        };
        bar([-0.01, DOORWAY_TOP + WIDE], [from - WIDE, from]);
        bar([-0.01, DOORWAY_TOP + WIDE], [to, to + WIDE]);
        bar(
            [DOORWAY_TOP, DOORWAY_TOP + WIDE],
            [from - 0.004, to + 0.004],
        );
    }
    // What the door closes against, on the side it does not open to.
    let mut stop = |y: [f32; 2], z: [f32; 2]| {
        let (low, high) = (Vec3::new(3.585, y[0], z[0]), Vec3::new(3.622, y[1], z[1]));
        put(&mut casing, (low + high) * 0.5, high - low, 0.003);
    };
    stop([-0.01, DOORWAY_TOP], [from, from + 0.045]);
    stop([-0.01, DOORWAY_TOP], [to - 0.04, to]);
    stop([DOORWAY_TOP - 0.035, DOORWAY_TOP], [from, to]);

    // Angles on the edges that feet wear out.
    const ABOVE: f32 = 0.0015;
    const ANGLE: f32 = 0.032;
    let mut angles = Surface::default();
    let [min, max] = PLATFORM;
    let mut angle = |low: Vec3, high: Vec3| angles.append(block(low, high));
    for (x, top) in [(0.5, 0.6), (0.8, 0.4), (1.1, 0.2)] {
        let (top, front) = (top + ABOVE, x + ABOVE);
        angle(
            Vec3::new(front - ANGLE, top - 0.003, min.z),
            Vec3::new(front, top, max.z),
        );
        angle(
            Vec3::new(front - 0.003, top - ANGLE, min.z),
            Vec3::new(front, top - 0.003, max.z),
        );
    }
    let (top, front) = (max.y + ABOVE, min.z - ABOVE);
    angle(
        Vec3::new(RAMP[1], top - 0.003, front),
        Vec3::new(max.x - ANGLE, top, front + ANGLE),
    );
    angle(
        Vec3::new(RAMP[1], top - ANGLE, front),
        Vec3::new(max.x, top - 0.003, front + 0.003),
    );

    let mut strips = Surface::default();
    let turn = Quat::from_rotation_x(-f32::atan2(max.y, min.z - RAMP_START));
    for strip in 0..6 {
        let along = 0.22 + 0.27 * strip as f32;
        let at = Vec3::new((RAMP[0] + RAMP[1]) * 0.5, 0.0, RAMP_START)
            + turn * Vec3::new(0.0, 0.0, along);
        let mut surface = Surface::block(Vec3::new(1.06, 0.004, 0.05), Vec2::ONE, Vec3::X);
        surface.transform(Mat4::from_rotation_translation(turn, at));
        strips.append(surface);
    }

    // A switch by the door, with a pipe to the ceiling.
    let wall = PARTITION[0];
    let z = DOORWAY[1] + 0.3;
    let mut switch = Surface::default();
    put(
        &mut switch,
        Vec3::new(wall - 0.018, 1.2, z),
        Vec3::new(0.045, 0.12, 0.08),
        0.008,
    );
    put(
        &mut switch,
        Vec3::new(wall - 0.044, 1.2, z),
        Vec3::new(0.012, 0.035, 0.016),
        0.003,
    );
    let mut pipes = Surface::default();
    let corner = |center: Vec3, from: Vec3, to: Vec3| {
        (0..=6).map(move |i| {
            let (sin, cos) = (i as f32 / 6.0 * FRAC_PI_2).sin_cos();
            center + from * cos + to * sin
        })
    };
    let (out, high) = (wall - 0.014, INSIDE[1].y - 0.014);
    let mut path = vec![Vec3::new(out, 1.25, z)];
    let bend = Vec3::new(out - 0.06, high - 0.06, z);
    path.extend(corner(bend, Vec3::X * 0.06, Vec3::Y * 0.06));
    path.push(Vec3::new(BEAMS[2] + 0.07, high, z));
    pipes.append(Surface::tube(&path, 0.009, 12));
    for y in [1.6, 2.2, 2.8] {
        put(
            &mut pipes,
            Vec3::new(wall - 0.006, y, z),
            Vec3::new(0.034, 0.018, 0.045),
            0.004,
        );
    }

    // A clock above the figure's side of the bench, at ten past ten.
    let face_to_room = Quat::from_rotation_x(FRAC_PI_2);
    let clock = Mat4::from_translation(Vec3::new(1.2, 2.2, INSIDE[0].z));
    let mut rim = Surface::lathe(
        &[
            (0.165, 0.0),
            (0.17, 0.03),
            (0.165, 0.045),
            (0.155, 0.048),
            (0.15, 0.036),
        ],
        64,
    );
    let mut face = Surface::lathe(&[(0.152, 0.036), (0.0, 0.036)], 48);
    let turned = clock * Mat4::from_quat(face_to_room);
    rim.transform(turned);
    face.transform(turned);
    let mut hands = Surface::default();
    let mut hand = |turns: f32, from: f32, to: f32, wide: f32, out: f32| {
        let mut bar = Surface::block(Vec3::new(wide, to - from, 0.002), Vec2::ONE, Vec3::X);
        bar.transform(
            clock
                * Mat4::from_translation(Vec3::Z * out)
                * Mat4::from_rotation_z(-turns * TAU)
                * Mat4::from_translation(Vec3::Y * (from + to) * 0.5),
        );
        hands.append(bar);
    };
    for hour in 0..12 {
        let long = if hour % 3 == 0 { 0.028 } else { 0.014 };
        hand(hour as f32 / 12.0, 0.14 - long, 0.14, 0.006, 0.0372);
    }
    hand(10.17 / 12.0, -0.02, 0.075, 0.009, 0.040);
    hand(10.0 / 60.0, -0.025, 0.115, 0.006, 0.043);

    let mut black = strips;
    black.append(rim);
    black.append(hands);
    Ok(vec![
        (trim, casing),
        (steel, angles),
        (steel, pipes),
        (rubber, black),
        (plastic, switch),
        (dial, face),
    ])
}

/// Steel bars and a sill, centered on the inner side of the hole and facing
/// `+Z`, which the scene turns towards the room.
pub fn window(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let paint = glb.plain("black paint", [0.028, 0.032, 0.032], 0.42);
    let stone = glb.plain("sill", [0.42, 0.40, 0.36], 0.7);
    let brass = metal(glb, "brass", [0.78, 0.57, 0.27], 0.3);
    let (.., width, height) = WINDOW;
    let deep = -WALL * 0.55;
    let mut frame = Surface::default();
    let mut bar = |center: Vec2, size: Vec2, thick: f32| {
        put(&mut frame, center.extend(deep), size.extend(thick), 0.003);
    };
    for side in [-1.0, 1.0] {
        let x = side * (width * 0.5 - 0.02);
        bar(Vec2::new(x, 0.0), Vec2::new(0.044, height), 0.06);
        let y = side * (height * 0.5 - 0.02);
        bar(Vec2::new(0.0, y), Vec2::new(width, 0.044), 0.06);
    }
    for column in 1..4 {
        let x = width * (column as f32 / 4.0 - 0.5);
        bar(Vec2::new(x, 0.0), Vec2::new(0.024, height), 0.036);
    }
    for row in 1..3 {
        let y = height * (row as f32 / 3.0 - 0.5);
        bar(Vec2::new(0.0, y), Vec2::new(width, 0.024), 0.036);
    }
    // The two panes in the middle open.
    let (w, h) = (width * 0.5, height * 2.0 / 3.0);
    for side in [-1.0, 1.0] {
        bar(
            Vec2::new(side * w * 0.5, height / 6.0),
            Vec2::new(0.04, h),
            0.05,
        );
        bar(
            Vec2::new(0.0, height / 6.0 + side * (h * 0.5 - 0.02)),
            Vec2::new(w, 0.04),
            0.05,
        );
    }
    let mut handle = Surface::default();
    put(
        &mut handle,
        Vec3::new(0.0, -height / 6.0 + 0.05, deep + 0.045),
        Vec3::new(0.016, 0.11, 0.014),
        0.005,
    );
    let mut sill = Surface::default();
    put(
        &mut sill,
        Vec3::new(0.0, -height * 0.5 - 0.018, -0.09),
        Vec3::new(width + 0.16, 0.045, 0.3),
        0.008,
    );
    Ok(vec![(paint, frame), (stone, sill), (brass, handle)])
}

/// Opens to `+X` around a post at the origin, and is along `+Z` when closed.
/// What passes in front of the frame stays inside of 0.915 m.
pub fn door(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let paint = wood(
        glb,
        &Wood {
            name: "blue painted wood",
            rgb: [92.0, 132.0, 138.0],
            contrast: 0.22,
            roughness: 0.42,
            worn: 0.2,
            salt: 340,
        },
    )?;
    let steel = metal(glb, "brushed steel", [0.56, 0.55, 0.53], 0.34);
    let rubber = glb.plain("rubber", [0.02, 0.02, 0.02], 0.85);
    const LOW: f32 = 0.01;
    const HIGH: f32 = 2.09;
    const THICK: f32 = 0.045;
    let middle = (LOW + HIGH) * 0.5;
    let (inner, outer) = (0.02, 0.895);
    let mut leaf = Boards::default();
    const PLANKS: usize = 7;
    let wide = (outer - inner) / PLANKS as f32;
    for plank in 0..PLANKS {
        leaf.add(
            Vec3::new(0.0, middle, inner + wide * (plank as f32 + 0.5)),
            Vec3::new(0.026, HIGH - LOW - 0.01, wide),
        );
    }
    for (y, high) in [(0.15, 0.24), (1.05, 0.13), (2.01, 0.14)] {
        leaf.add(
            Vec3::new(0.0, y, (inner + outer) * 0.5),
            Vec3::new(THICK, high, outer - inner - 0.16),
        );
    }
    for z in [inner + 0.045, outer - 0.045] {
        leaf.add(
            Vec3::new(0.0, middle, z),
            Vec3::new(THICK, HIGH - LOW, 0.09),
        );
    }
    let mut metal = Surface::lathe(
        &[
            (0.0, 0.004),
            (0.024, 0.004),
            (0.026, 0.008),
            (0.026, 2.088),
            (0.024, 2.095),
            (0.0, 2.095),
        ],
        32,
    );
    for side in [-1.0, 1.0] {
        let x = side * THICK * 0.5;
        // Straps that hold the leaf to the post, a plate for feet and a handle.
        for y in [0.3, 1.8] {
            put(
                &mut metal,
                Vec3::new(x, y, 0.13),
                Vec3::new(0.008, 0.045, 0.24),
                0.002,
            );
        }
        put(
            &mut metal,
            Vec3::new(x, 0.15, 0.45),
            Vec3::new(0.004, 0.2, 0.66),
            0.001,
        );
        put(
            &mut metal,
            Vec3::new(x, 1.12, 0.845),
            Vec3::new(0.008, 0.32, 0.055),
            0.002,
        );
        let grip: Vec<Vec3> = (0..=24)
            .map(|i| {
                // A half circle stretched along the leaf.
                let (sin, cos) = (i as f32 / 24.0 * TAU * 0.5).sin_cos();
                let out = sin.max(0.0).powf(0.35) * 0.05;
                Vec3::new(x + side * out, 1.12 - cos * 0.115, 0.845)
            })
            .collect();
        metal.append(Surface::tube(&grip, 0.0085, 16));
    }
    let mut seal = Surface::default();
    put(
        &mut seal,
        Vec3::new(0.0, middle, 0.9),
        Vec3::new(0.018, HIGH - LOW, 0.028),
        0.006,
    );
    Ok(vec![(paint, leaf.surface), (steel, metal), (rubber, seal)])
}

fn block(min: Vec3, max: Vec3) -> Surface {
    let mut surface = Surface::block(max - min, Vec2::ONE, Vec3::X);
    surface.transform(Mat4::from_translation((min + max) * 0.5));
    surface
}

/// Adds a box with round edges.
pub fn put(to: &mut Surface, center: Vec3, size: Vec3, radius: f32) {
    let mut surface = Surface::rounded(size, radius, 2, 1.0);
    surface.transform(Mat4::from_translation(center));
    to.append(surface);
}
