//! The scene and its models, checked without a GPU.

use std::collections::BTreeMap;
use std::path::Path;

use quilha_engine::assets::{self, Clip, Model, Values};
use quilha_engine::glam::{Mat4, Quat, Vec3};
use quilha_engine::scene::{
    Body, ComponentData, ComponentKind, Document, EntityRecord, check_boxes, check_models,
};

fn document() -> Document {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/workshop.ron");
    Document::open(&path).expect("the scene is valid")
}

fn model(name: &str) -> Model {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/{name}.glb"));
    assets::load_gltf(&path).expect("the model loads")
}

#[test]
fn the_scene_is_canonical_and_its_models_load() {
    let document = document();
    let path = document.path().expect("it came from a file");
    let text = std::fs::read_to_string(path).expect("the scene is there");
    assert_eq!(
        document.to_ron().expect("it can be written"),
        text.replace("\r\n", "\n")
    );
    check_models(&document).expect("its models load");
    check_boxes(&document).expect("its boxes can be baked");
}

/// The rules of the game look for these.
#[test]
fn the_scene_has_what_the_game_uses() {
    let document = document();
    for (id, kind) in [
        ("player", ComponentKind::Walker),
        ("player-camera", ComponentKind::Camera),
        ("door", ComponentKind::Body),
        ("figure", ComponentKind::Animation),
        ("figure-area", ComponentKind::BoxCollider),
        ("crate-1", ComponentKind::Body),
        ("crate-6", ComponentKind::Body),
        ("ball", ComponentKind::BallCollider),
        ("can-1", ComponentKind::CylinderCollider),
        ("can-2", ComponentKind::CylinderCollider),
        ("toolbox", ComponentKind::Body),
        ("window", ComponentKind::BoxCollider),
        ("lamp-store", ComponentKind::Model),
    ] {
        let entity = document.entities().iter().find(|entity| entity.id == id);
        let entity = entity.unwrap_or_else(|| panic!("no {id}"));
        assert!(entity.component(kind).is_some(), "{id} has no {kind}");
    }
}

// What is solid.

/// The corners of something convex, and the directions that can tell it from
/// something else: those across its faces and those along its edges.
struct Solid {
    corners: Vec<Vec3>,
    faces: Vec<Vec3>,
    edges: Vec<Vec3>,
}

impl Solid {
    fn cuboid(place: Mat4, size: Vec3, center: Vec3) -> Self {
        let corners = (0..8)
            .map(|i| {
                let sign = |bit: u32| if i >> bit & 1 == 1 { 0.5 } else { -0.5 };
                let corner = Vec3::new(sign(0), sign(1), sign(2));
                place.transform_point3(center + size * corner)
            })
            .collect();
        let axes: Vec<_> = Vec3::AXES
            .iter()
            .map(|&axis| place.transform_vector3(axis).normalize())
            .collect();
        Self {
            corners,
            faces: axes.clone(),
            edges: axes,
        }
    }

    fn triangle(corners: [Vec3; 3]) -> Self {
        let [a, b, c] = corners;
        Self {
            corners: corners.to_vec(),
            faces: vec![(b - a).cross(c - a)],
            edges: vec![b - a, c - b, a - c],
        }
    }

    /// How far one goes into the other, in the direction where that is least.
    /// Not positive when they do not touch.
    fn overlap(&self, other: &Self) -> f32 {
        let across = self
            .edges
            .iter()
            .flat_map(|a| other.edges.iter().map(|b| a.cross(*b)));
        self.faces
            .iter()
            .chain(&other.faces)
            .copied()
            .chain(across)
            .filter_map(Vec3::try_normalize)
            .map(|axis| {
                let span = |solid: &Self| {
                    let along = solid.corners.iter().map(|corner| corner.dot(axis));
                    along.fold((f32::MAX, f32::MIN), |(low, high), at| {
                        (low.min(at), high.max(at))
                    })
                };
                let (a, b) = (span(self), span(other));
                (a.1 - b.0).min(b.1 - a.0)
            })
            .fold(f32::MAX, f32::min)
    }

    fn moved(&self, by: Vec3) -> Self {
        Self {
            corners: self.corners.iter().map(|corner| *corner + by).collect(),
            faces: self.faces.clone(),
            edges: self.edges.clone(),
        }
    }
}

fn place(document: &Document, entity: &EntityRecord) -> Mat4 {
    let own = match entity.component(ComponentKind::Transform) {
        Some(ComponentData::Transform(transform)) => transform.matrix(),
        _ => Mat4::IDENTITY,
    };
    let above = entity.parent.as_ref().and_then(|parent| {
        let mut all = document.entities().iter();
        all.find(|other| other.id == *parent)
    });
    above.map_or(own, |above| place(document, above) * own)
}

fn triangles(model: &Model) -> Vec<[Vec3; 3]> {
    model
        .instances
        .iter()
        .flat_map(|instance| {
            let primitive = &model.primitives[instance.primitive];
            primitive.indices.as_chunks::<3>().0.iter().map(|triangle| {
                triangle.map(|index| {
                    let position = primitive.positions[index as usize];
                    instance.transform.transform_point3(position)
                })
            })
        })
        .collect()
}

/// Everything that stops others, by id. A ball is the box around it, and so are
/// a can and the player.
fn solids(document: &Document) -> BTreeMap<String, Solid> {
    let mut solids = BTreeMap::new();
    for entity in document.entities() {
        let at = place(document, entity);
        for data in &entity.components {
            let solid = match data {
                ComponentData::BoxCollider(collider) if !collider.sensor => {
                    Solid::cuboid(at, collider.size.into(), collider.offset.into())
                }
                ComponentData::BallCollider(collider) => {
                    let center = at.transform_point3(collider.offset.into());
                    let size = Vec3::splat(collider.radius * 2.0);
                    Solid::cuboid(Mat4::from_translation(center), size, Vec3::ZERO)
                }
                ComponentData::CylinderCollider(collider) => {
                    let wide = collider.radius * 2.0;
                    let size = Vec3::new(wide, collider.height, wide);
                    Solid::cuboid(at, size, collider.offset.into())
                }
                ComponentData::Walker(walker) => {
                    let wide = walker.radius * 2.0;
                    let size = Vec3::new(wide, walker.height, wide);
                    let feet = Mat4::from_translation(at.w_axis.truncate());
                    Solid::cuboid(feet, size, Vec3::Y * walker.height * 0.5)
                }
                _ => continue,
            };
            solids.insert(entity.id.clone(), solid);
        }
    }
    solids
}

#[test]
fn what_moves_starts_on_top_of_something_and_inside_of_nothing() {
    let document = document();
    let solids = solids(&document);
    let building: Vec<_> = triangles(&model("shell"))
        .into_iter()
        .map(Solid::triangle)
        .collect();
    let mut found = 0;
    for entity in document.entities() {
        let falls = matches!(
            entity.component(ComponentKind::Body),
            Some(ComponentData::Body(Body::Dynamic))
        );
        if !falls && entity.id != "player" {
            continue;
        }
        found += 1;
        let deepest = |own: &Solid| {
            let others = solids
                .iter()
                .filter(|(id, _)| **id != entity.id)
                .map(|(id, solid)| (id.as_str(), solid));
            let building = building.iter().map(|solid| ("the building", solid));
            others
                .chain(building)
                .map(|(id, solid)| (own.overlap(solid), id))
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .expect("there are others")
        };
        let own = &solids[&entity.id];
        // The slack is for rounding: the player stands on the floor.
        let (depth, other) = deepest(own);
        assert!(depth < 1e-4, "{} is {depth} m inside {other}", entity.id);
        let (depth, _) = deepest(&own.moved(Vec3::NEG_Y * 0.002));
        assert!(depth > 0.0, "{} has nothing under it", entity.id);
    }
    assert_eq!(found, 11, "6 crates, a ball, 3 small things and the player");
}

/// It is seen as planks and walked on as boxes.
#[test]
fn the_platform_is_solid_where_it_is_seen() {
    let document = document();
    let solids = solids(&document);
    let boxes: Vec<_> = solids
        .iter()
        .filter(|(id, _)| id.starts_with("platform"))
        .collect();
    assert_eq!(boxes.len(), 4, "the platform, two steps and the ramp");
    let planks: Vec<Vec3> = triangles(&model("platform"))
        .into_iter()
        .flatten()
        .collect();
    let point = |at| Solid::cuboid(Mat4::from_translation(at), Vec3::splat(0.004), Vec3::ZERO);
    for &at in &planks {
        let inside = boxes
            .iter()
            .any(|(_, solid)| point(at).overlap(solid) > 0.0);
        assert!(inside, "the plank at {at} is not solid");
    }
    for (id, solid) in boxes {
        // Those of the tops: the ramp is as thick as to end in the platform.
        for &corner in solid.corners.iter().filter(|corner| corner.y > 0.1) {
            let near = planks.iter().map(|at| at.distance(corner));
            let near = near.fold(f32::MAX, f32::min);
            assert!(near < 0.03, "{id} has no plank at {corner}: {near} m");
        }
    }
}

/// Walking next to thousands of them takes milliseconds.
#[test]
fn what_is_solid_has_few_triangles() {
    let document = document();
    let solid = document.entities().iter().filter_map(|entity| {
        entity.component(ComponentKind::MeshCollider)?;
        match entity.component(ComponentKind::Model) {
            Some(ComponentData::Model(model)) => Some(model.path.clone()),
            _ => None,
        }
    });
    for path in solid {
        let name = Path::new(&path).file_stem().and_then(|name| name.to_str());
        let count = triangles(&model(name.expect("it has a name"))).len();
        assert!(count < 4000, "{path} has {count}");
    }
}

#[test]
fn the_door_opens_without_touching_its_frame_or_its_stop() {
    let document = document();
    let mut all = document.entities().iter();
    let door = all.find(|entity| entity.id == "door").expect("a door");
    let closed = place(&document, door);
    const STOP: f32 = 3.6225;
    // Free from wall to wall.
    let (low, high) = (Vec3::new(3.45, 0.0, -1.45), Vec3::new(3.85, 2.1, -0.5));
    for name in ["shell", "details"] {
        for triangle in triangles(&model(name)) {
            let [a, b, c] = triangle;
            let (min, max) = (a.min(b).min(c), a.max(b).max(c));
            let inside = min.cmplt(high - 1e-4).all() && max.cmpgt(low + 1e-4).all();
            // What the door closes against is at the edges, on one side.
            let beside = max.z < low.z + 0.046 || min.z > high.z - 0.041 || min.y > 2.064;
            let stop = name == "details" && min.x > 3.584 && max.x < STOP && beside;
            if stop {
                continue;
            }
            assert!(!inside, "{name} is in the doorway: {triangle:?}");
        }
    }
    let corners: Vec<Vec3> = triangles(&model("door")).into_iter().flatten().collect();
    for degrees in 0..=90 {
        let place = closed * Mat4::from_rotation_y((degrees as f32).to_radians());
        for &corner in &corners {
            let at = place.transform_point3(corner);
            assert!(at.y > 0.002, "{corner} is in the floor");
            let free = at.z > low.z + 0.046 && at.z < high.z - 0.041 && at.y < 2.064;
            assert!(at.x > STOP || free, "{corner} is in the stop at {degrees}");
            if at.x > low.x && at.x < high.x {
                let free = at.z > low.z + 0.002 && at.z < high.z - 0.002 && at.y < high.y - 0.002;
                assert!(
                    free,
                    "{corner} touches the frame at {degrees} degrees: {at}"
                );
            }
        }
    }
}

// The figure.

/// Joints by name, in the order of the generator.
const NAMES: [&str; 17] = [
    "hips",
    "spine",
    "chest",
    "neck",
    "head",
    "upper-arm-right",
    "forearm-right",
    "hand-right",
    "upper-arm-left",
    "forearm-left",
    "hand-left",
    "thigh-right",
    "shin-right",
    "foot-right",
    "thigh-left",
    "shin-left",
    "foot-left",
];

/// Where a clip puts each joint after `time` seconds, from the origin of the
/// model.
fn pose(model: &Model, clip: Option<&Clip>, time: f32) -> BTreeMap<&'static str, Mat4> {
    let mut places: Vec<_> = model.nodes.iter().map(|node| node.rest).collect();
    for channel in clip.iter().flat_map(|clip| &clip.channels) {
        let next = channel.times.partition_point(|&key| key <= time);
        let next = next.clamp(1, channel.times.len() - 1);
        let (from, to) = (channel.times[next - 1], channel.times[next]);
        let t = ((time - from) / (to - from)).clamp(0.0, 1.0);
        let place = &mut places[channel.node];
        match &channel.values {
            Values::Translation(keys) => place.translation = keys[next - 1].lerp(keys[next], t),
            Values::Rotation(keys) => place.rotation = keys[next - 1].slerp(keys[next], t),
            Values::Scale(keys) => place.scale = keys[next - 1].lerp(keys[next], t),
        }
    }
    let mut globals: Vec<Mat4> = Vec::new();
    for (node, place) in model.nodes.iter().zip(&places) {
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| globals[parent]);
        globals.push(above * place.matrix());
    }
    let joints = &model.skins[0].joints;
    NAMES
        .into_iter()
        .zip(joints.iter().map(|&joint| globals[joint]))
        .collect()
}

fn at(pose: &BTreeMap<&str, Mat4>, joint: &str) -> Vec3 {
    pose[joint].w_axis.truncate()
}

fn clip<'a>(model: &'a Model, name: &str) -> &'a Clip {
    let clip = model.clips.iter().find(|clip| clip.name == name);
    clip.unwrap_or_else(|| panic!("no clip {name}"))
}

/// More often than its keys, so that what is between them counts too.
const SAMPLES: usize = 333;

fn samples(clip: &Clip) -> impl Iterator<Item = f32> {
    (0..=SAMPLES).map(|i| clip.duration * i as f32 / SAMPLES as f32)
}

#[test]
fn the_figure_has_its_joints_and_clips() {
    let figure = model("figure");
    assert_eq!(figure.skins[0].joints.len(), 17);
    let clips: Vec<_> = figure
        .clips
        .iter()
        .map(|clip| (clip.name.as_str(), clip.duration))
        .collect();
    assert_eq!(clips, [("idle", 4.0), ("wave", 2.0)]);
    for primitive in &figure.primitives {
        assert_eq!(primitive.influences.len(), primitive.positions.len());
    }
    // It stands on its origin, at rest and with its arms a little away.
    let (low, high) = figure.bounds().expect("it has a mesh");
    assert!(low.y.abs() < 0.002, "its feet are at {}", low.y);
    assert!((1.7..1.85).contains(&high.y), "its height is {}", high.y);
    let rest = pose(&figure, None, 0.0);
    let away = at(&rest, "hand-left").x - at(&rest, "upper-arm-left").x;
    assert!((0.05..0.2).contains(&away), "{away}");
}

#[test]
fn the_feet_of_the_figure_stay_where_they_are() {
    let figure = model("figure");
    let rest = pose(&figure, None, 0.0);
    for name in ["idle", "wave"] {
        let clip = clip(&figure, name);
        for time in samples(clip) {
            let pose = pose(&figure, Some(clip), time);
            for foot in ["foot-right", "foot-left"] {
                let slid = at(&pose, foot).distance(at(&rest, foot));
                assert!(slid < 5e-4, "{name}: {foot} slid {slid} m at {time} s");
                let turn = pose[foot].to_scale_rotation_translation().1;
                let turn = turn.angle_between(Quat::IDENTITY).to_degrees();
                assert!(turn < 0.2, "{name}: {foot} turned {turn} at {time} s");
            }
        }
    }
}

#[test]
fn the_clips_go_around_without_a_jump() {
    let figure = model("figure");
    for name in ["idle", "wave"] {
        let clip = clip(&figure, name);
        let poses: Vec<_> = samples(clip)
            .map(|time| pose(&figure, Some(clip), time))
            .collect();
        let (first, last) = (&poses[0], &poses[SAMPLES]);
        for joint in NAMES {
            let jump = at(first, joint).distance(at(last, joint));
            assert!(jump < 1e-5, "{name}: {joint} jumps {jump} m");
        }
        // Nor does it change its speed there more than anywhere else.
        let hand = |i: usize| at(&poses[i % SAMPLES], "hand-right");
        let change = |i: usize| (hand(i + 2) - hand(i + 1)).distance(hand(i + 1) - hand(i));
        let largest = (0..SAMPLES - 3).map(change).fold(0.0, f32::max);
        let seam = (SAMPLES - 3..SAMPLES).map(change).fold(0.0, f32::max);
        assert!(
            seam <= largest * 1.5,
            "{name}: {seam} at the seam, {largest}"
        );
    }
}

/// The front of the figure is `+Z`.
#[test]
fn elbows_bend_to_the_front_and_knees_to_the_back() {
    let figure = model("figure");
    for name in ["idle", "wave"] {
        let clip = clip(&figure, name);
        for time in samples(clip) {
            let pose = pose(&figure, Some(clip), time);
            for (upper, middle, end, front) in [
                ("upper-arm-right", "forearm-right", "hand-right", 1.0),
                ("upper-arm-left", "forearm-left", "hand-left", 1.0),
                ("thigh-right", "shin-right", "foot-right", -1.0),
                ("thigh-left", "shin-left", "foot-left", -1.0),
            ] {
                // Seen from the first bone, whose axes are those of the body
                // at rest.
                let from_first = pose[upper].inverse();
                let to = |joint| from_first.transform_point3(at(&pose, joint));
                let (first, second) = (to(middle), to(end) - to(middle));
                let straight = first * (second.length() / first.length());
                let bend = (second - straight).z * front;
                assert!(bend > 0.0, "{name}: {end} bends {bend} at {time} s");
            }
        }
    }
}

#[test]
fn the_figure_waves_with_its_hand_up() {
    let figure = model("figure");
    let clip = clip(&figure, "wave");
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for time in samples(clip) {
        let pose = pose(&figure, Some(clip), time);
        let hand = at(&pose, "hand-right");
        assert!(hand.y > at(&pose, "upper-arm-right").y + 0.05, "{hand}");
        // Away from the head, which is 8 cm wide on each side.
        assert!(at(&pose, "head").x - hand.x > 0.2, "{hand}");
        // The palm is on the side of the body when the arm hangs.
        let palm = pose["hand-right"].transform_vector3(Vec3::X);
        assert!(palm.z > 0.7, "the palm faces {palm}");
        (low, high) = (low.min(hand.x), high.max(hand.x));
    }
    assert!(high - low > 0.12, "it moves {} m", high - low);
}
