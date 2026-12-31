//! Plays the clips of skinned models.
//!
//! [`advance`] moves the clocks at each step, and a [`Poser`] works out where the
//! joints are when it is time to draw.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{With, Without};
use bevy_ecs::world::World;
use glam::{Mat4, Quat, Vec3};
use quilha_assets::{
    AssetError, Bones, Clip, HumanBone, Model, Node, Placement, Skin, front, load_bones,
};
use quilha_render::Pose;

use crate::character::{Eyes, eyes_of};
use crate::gestures::Acting;
use crate::locomotion::{Moving, Shown, walker_ahead};
use crate::scene::{Animation, Locomotion};

/// Clips that can be mixed. Only changing clips many times within a fade needs
/// more, and by then the oldest one hardly shows.
const MAX_LAYERS: usize = 4;

/// What bends the meshes of a model.
#[derive(Debug, Clone)]
pub(crate) struct Rig {
    pub nodes: Vec<Node>,
    pub skins: Vec<Skin>,
    /// The nodes that are human bones.
    pub bones: Bones,
    /// By [`Animation::file`]; those of the model itself are under no name.
    clips: HashMap<String, Arc<[Clip]>>,
}

impl Rig {
    /// `None` if nothing in the model bends.
    pub fn of(model: &Model) -> Option<Self> {
        (!model.skins.is_empty()).then(|| Self {
            nodes: model.nodes.clone(),
            skins: model.skins.clone(),
            bones: Bones::recognize(&model.nodes),
            clips: HashMap::from([(String::new(), model.clips.clone().into())]),
        })
    }

    /// With the bones corrected by the map beside the model in `path`, if there is
    /// one.
    pub fn mapped(mut self, path: &Path) -> Result<Self, AssetError> {
        self.bones = load_bones(path, &self.nodes)?;
        Ok(self)
    }

    /// Gives it the clips of a file, which move its own nodes.
    pub fn add(&mut self, file: &str, clips: Arc<[Clip]>) {
        self.clips.insert(file.to_owned(), clips);
    }

    pub fn has(&self, file: &str) -> bool {
        self.clips.contains_key(file)
    }

    /// The node of a human bone, or else the first one with this name.
    pub fn bone(&self, name: &str) -> Option<usize> {
        let human = HumanBone::from_name(name).and_then(|bone| self.bones.get(bone));
        human.or_else(|| self.nodes.iter().position(|node| node.name == name))
    }

    /// What [`Self::bone`] finds, the human ones first.
    pub fn bone_names(&self) -> Vec<String> {
        let human = self.bones.iter().map(|(bone, _)| bone.name().to_owned());
        let mut names: Vec<String> = human.collect();
        for node in &self.nodes {
            if !node.name.is_empty() && !names.contains(&node.name) {
                names.push(node.name.clone());
            }
        }
        names
    }

    /// The clip that [`Animation::file`] and [`Animation::clip`] name.
    fn clip(&self, file: &str, name: &str) -> Option<&Clip> {
        find_clip(self.clips.get(file)?, name)
    }

    /// Those that [`Animation::clip`] can name with this [`Animation::file`].
    pub fn names(&self, file: &str) -> Vec<String> {
        let clips = self.clips.get(file).into_iter().flat_map(|clips| &**clips);
        clips.map(|clip| clip.name.clone()).collect()
    }

    /// The names of the clips, if [`Animation::clip`] is none of them. What is
    /// wrong with a file that is not here is told where it is read.
    pub fn names_without(&self, file: &str, name: &str) -> Option<Vec<String>> {
        let missing = !name.is_empty() && self.has(file) && self.clip(file, name).is_none();
        missing.then(|| self.names(file))
    }
}

/// The one with this name, or the first one without a name.
pub(crate) fn find_clip<'a>(clips: &'a [Clip], name: &str) -> Option<&'a Clip> {
    if name.is_empty() {
        clips.first()
    } else {
        clips.iter().find(|clip| clip.name == name)
    }
}

/// The clocks of an [`Animation`]. Clips are kept by name, as they are only
/// looked up in the model to draw them.
#[derive(Component, Debug)]
pub(crate) struct Playing {
    /// Never empty. Each one covers the ones before it as it fades in.
    layers: Vec<Layer>,
    /// How far the last step took the clips, and the fades.
    moved: f64,
    dt: f32,
}

#[derive(Debug)]
struct Layer {
    file: String,
    clip: String,
    repeat: bool,
    /// Seconds of the clip already played, not wrapped.
    time: f64,
    /// Seconds since it began to fade in, out of `fade`.
    faded: f32,
    fade: f32,
}

impl Playing {
    /// A clip held at a time, for what shows it without steps.
    pub fn at(animation: &Animation, time: f32) -> Self {
        let layer = Layer {
            time: f64::from(time),
            ..Layer::new(animation, 0.0)
        };
        Self {
            layers: vec![layer],
            moved: 0.0,
            dt: 0.0,
        }
    }
}

impl Layer {
    fn new(animation: &Animation, fade: f32) -> Self {
        Self {
            file: animation.file.clone(),
            clip: animation.clip.clone(),
            repeat: animation.repeat,
            time: 0.0,
            faded: 0.0,
            fade,
        }
    }

    fn plays(&self, animation: &Animation) -> bool {
        self.clip == animation.clip && self.file == animation.file
    }

    /// From 0 to 1, `back` seconds ago.
    fn weight(&self, back: f32) -> f32 {
        if self.fade > 0.0 {
            ((self.faded - back) / self.fade).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }
}

impl Playing {
    fn new(animation: &Animation) -> Self {
        Self {
            layers: vec![Layer::new(animation, 0.0)],
            moved: 0.0,
            dt: 0.0,
        }
    }

    /// Starts a step that may not move the clocks: from now on, the pose is drawn
    /// as it is.
    pub fn hold(&mut self) {
        (self.moved, self.dt) = (0.0, 0.0);
    }

    fn advance(&mut self, animation: &Animation, dt: f32) {
        let covered = self.layers.iter().rposition(|l| l.weight(0.0) >= 1.0);
        self.layers.drain(..covered.unwrap_or(0));
        match self.layers.last_mut() {
            Some(top) if top.plays(animation) => top.repeat = animation.repeat,
            _ => {
                if self.layers.len() == MAX_LAYERS {
                    self.layers.remove(0);
                }
                self.layers.push(Layer::new(animation, animation.fade));
            }
        }
        self.moved = f64::from(dt) * f64::from(animation.speed);
        self.dt = dt;
        for layer in &mut self.layers {
            layer.time += self.moved;
            layer.faded += dt;
        }
    }
}

/// Moves the clocks of every [`Animation`] by `dt` seconds, and notices the ones
/// that changed.
pub(crate) fn advance(world: &mut World, dt: f32) {
    let mut stopped = world.query_filtered::<Entity, (With<Playing>, Without<Animation>)>();
    let stopped: Vec<Entity> = stopped.iter(world).collect();
    for entity in stopped {
        world.entity_mut(entity).remove::<Playing>();
    }
    let mut started = world.query_filtered::<(Entity, &Animation), Without<Playing>>();
    let started: Vec<_> = started
        .iter(world)
        .map(|(entity, animation)| (entity, Playing::new(animation)))
        .collect();
    for (entity, playing) in started {
        world.entity_mut(entity).insert(playing);
    }
    let mut playing = world.query::<(&Animation, &mut Playing)>();
    for (animation, mut playing) in playing.iter_mut(world) {
        playing.advance(animation, dt);
    }
}

/// Works out poses, one after the other in the same memory.
#[derive(Default)]
pub(crate) struct Poser {
    nodes: Vec<Placement>,
    /// Of the layer being mixed in.
    layer: Vec<Placement>,
    /// The nodes that something is about: those from a bone up.
    upper: Vec<bool>,
    /// From each node to the model.
    worlds: Vec<Mat4>,
}

impl Poser {
    /// Places the nodes as `entity` has them, `alpha` of the way from the step
    /// before the last one (0) to the last one (1). Without an [`Animation`] or a
    /// [`Locomotion`] they are at rest. `matrix` is from the entity to the world.
    pub fn pose(&mut self, rig: &Rig, world: &World, entity: Entity, matrix: Mat4, alpha: f32) {
        rest(&mut self.nodes, rig);
        if let Some(locomotion) = world.get::<Locomotion>(entity) {
            let moving = world.get::<Moving>(entity);
            let mut gone = self.go(rig, locomotion, moving, alpha);
            let mut acts = 0.0_f32;
            if let Some(acting) = world.get::<Acting>(entity) {
                for (shown, legs) in acting.shown(alpha) {
                    acts = acts.max(shown.weight);
                    gone = self.act(rig, &shown, legs, gone);
                }
            }
            let facing = moving.and_then(|moving| moving.facing(alpha));
            let facing = facing.or_else(|| walker_ahead(world, entity));
            let turn = facing.map_or(Mat4::IDENTITY, |facing| turned(rig, matrix, facing));
            self.connect(rig);
            let base = turn * Mat4::from_translation(-gone);
            for world in &mut self.worlds {
                *world = base * *world;
            }
            if acts > 0.0
                && let Some(eyes) = eyes_of(world, entity)
            {
                self.raise_arms(rig, turn, matrix.inverse(), &eyes, acts);
            }
            return;
        }
        if let Some(animation) = world.get::<Animation>(entity) {
            if let Some(playing) = world.get::<Playing>(entity) {
                self.mix(rig, playing, alpha);
            } else if let Some(clip) = rig.clip(&animation.file, &animation.clip) {
                // No step was taken yet.
                clip.apply(&mut self.nodes, 0.0);
            }
        }
        self.connect(rig);
    }

    /// Places the nodes as a [`Locomotion`] has them, and returns how far the
    /// clips take the body from its place.
    fn go(
        &mut self,
        rig: &Rig,
        locomotion: &Locomotion,
        moving: Option<&Moving>,
        alpha: f32,
    ) -> Vec3 {
        let Some(moving) = moving else {
            // No step was taken yet.
            let (file, clip) = Locomotion::named(&locomotion.idle);
            let idle = rig.clip(file, clip).filter(|_| !locomotion.idle.is_empty());
            if let Some(idle) = idle {
                idle.apply(&mut self.nodes, 0.0);
            }
            return Vec3::ZERO;
        };
        // What has no clip is at rest.
        let shown: f32 = moving.shown(alpha).map(|shown| shown.weight).sum();
        let (mut total, mut gone) = ((1.0 - shown).max(0.0), Vec3::ZERO);
        for shown in moving.shown(alpha) {
            let Some(clip) = rig.clip(shown.file, shown.clip) else {
                continue;
            };
            rest(&mut self.layer, rig);
            clip.apply(&mut self.layer, shown.time);
            total += shown.weight;
            // One over the other, each ends up with its part of the whole.
            let part = shown.weight / total;
            gone = gone.lerp(shown.gone, part);
            self.blend(part);
        }
        gone
    }

    /// Covers the body above the waist with what a gesture shows of it, and `legs`
    /// of the rest. Returns how far the clips now take the body, which was `gone`.
    fn act(&mut self, rig: &Rig, shown: &Shown<'_>, legs: f32, gone: Vec3) -> Vec3 {
        let Some(clip) = rig.clip(shown.file, shown.clip) else {
            return gone;
        };
        rest(&mut self.layer, rig);
        clip.apply(&mut self.layer, shown.time);
        // A spine of a single bone has only the last of these.
        let spine = [HumanBone::Spine, HumanBone::Chest, HumanBone::UpperChest];
        let Some(waist) = spine.into_iter().find_map(|bone| rig.bones.get(bone)) else {
            // Nothing tells the legs from the rest.
            self.blend(shown.weight);
            return gone.lerp(shown.gone, shown.weight);
        };
        self.upper.clear();
        for (index, node) in rig.nodes.iter().enumerate() {
            let above = node.parent.is_some_and(|parent| self.upper[parent]);
            self.upper.push(above || index == waist);
        }
        let turn_of = |nodes: &[Placement]| {
            let mut turn = Quat::IDENTITY;
            let mut next = rig.nodes[waist].parent;
            while let Some(node) = next {
                turn = nodes[node].rotation * turn;
                next = rig.nodes[node].parent;
            }
            turn
        };
        let below = turn_of(&self.layer);
        let whole = shown.weight * legs;
        for (index, above) in self.layer.iter().enumerate() {
            if !self.upper[index] {
                mix(&mut self.nodes[index], above, whole);
            }
        }
        // The chest goes where the clip has it, and not where the hips of a walk
        // would take it.
        let turn = turn_of(&self.nodes).inverse() * below;
        self.layer[waist].rotation = (turn * self.layer[waist].rotation).normalize();
        for (index, above) in self.layer.iter().enumerate() {
            if self.upper[index] {
                mix(&mut self.nodes[index], above, shown.weight);
            }
        }
        gone.lerp(shown.gone, whole)
    }

    /// Brings the arms to where the eyes of the player see them as those of the clip
    /// would, which bend with the body, and turns them up and down with the look.
    /// `turn` is that of the body, and `local` is from the world to the model.
    fn raise_arms(&mut self, rig: &Rig, turn: Mat4, local: Mat4, eyes: &Eyes, weight: f32) {
        let Some(head) = rig.bones.get(HumanBone::Head) else {
            return;
        };
        let mut rest = Mat4::IDENTITY;
        let mut next = Some(head);
        while let Some(node) = next {
            rest = rig.nodes[node].rest.matrix() * rest;
            next = rig.nodes[node].parent;
        }
        let (_, level, rest) = (turn * rest).to_scale_rotation_translation();
        let (_, bent, now) = self.worlds[head].to_scale_rotation_translation();
        // As far as the clip bends the head, the eyes do not.
        let level = Quat::IDENTITY.slerp((level * bent.inverse()).normalize(), weight);
        let back = (rest - now) * weight;
        let at = local.transform_point3(eyes.position);
        let side = local.transform_vector3(eyes.right).normalize_or(Vec3::X);
        let place = Mat4::from_translation(at)
            * Mat4::from_axis_angle(side, eyes.pitch * weight)
            * Mat4::from_quat(level)
            * Mat4::from_translation(back - at);
        let arm = |shoulder, arm| rig.bones.get(shoulder).or_else(|| rig.bones.get(arm));
        let arms = [
            arm(HumanBone::LeftShoulder, HumanBone::LeftUpperArm),
            arm(HumanBone::RightShoulder, HumanBone::RightUpperArm),
        ];
        self.upper.clear();
        for (index, node) in rig.nodes.iter().enumerate() {
            let within = node.parent.is_some_and(|parent| self.upper[parent]);
            self.upper.push(within || arms.contains(&Some(index)));
            if self.upper[index] {
                self.worlds[index] = place * self.worlds[index];
            }
        }
    }

    /// Takes the nodes `weight` of the way to the layer.
    fn blend(&mut self, weight: f32) {
        if weight >= 1.0 {
            std::mem::swap(&mut self.nodes, &mut self.layer);
            return;
        }
        for (below, above) in self.nodes.iter_mut().zip(&self.layer) {
            mix(below, above, weight);
        }
    }

    /// The nodes of the pose last worked out without what is at `root` and below
    /// it, which shrinks into its place. `root` is of a rig last posed.
    pub fn shrink(&mut self, rig: &Rig, root: usize) {
        // Not to nothing, or it would have no normals.
        let point = self.worlds[root] * Mat4::from_scale(Vec3::splat(1e-3));
        self.upper.clear();
        for (index, node) in rig.nodes.iter().enumerate() {
            let within = node.parent.is_some_and(|parent| self.upper[parent]);
            self.upper.push(within || index == root);
            if self.upper[index] {
                self.worlds[index] = point;
            }
        }
    }

    /// From a node to the model, in the pose last worked out.
    pub fn node(&self, node: usize) -> Mat4 {
        self.worlds[node]
    }

    fn mix(&mut self, rig: &Rig, playing: &Playing, alpha: f32) {
        let back = playing.moved * f64::from(1.0 - alpha);
        for (index, layer) in playing.layers.iter().enumerate() {
            let weight = layer.weight(playing.dt * (1.0 - alpha));
            if index > 0 && weight <= 0.0 {
                continue;
            }
            rest(&mut self.layer, rig);
            if let Some(clip) = rig.clip(&layer.file, &layer.clip) {
                let (time, duration) = (layer.time - back, f64::from(clip.duration));
                let time = if layer.repeat && duration > 0.0 {
                    time.rem_euclid(duration)
                } else {
                    time
                };
                clip.apply(&mut self.layer, time as f32);
            }
            self.blend(if index == 0 { 1.0 } else { weight });
        }
    }

    fn connect(&mut self, rig: &Rig) {
        self.worlds.clear();
        // Parents come first.
        for (node, place) in rig.nodes.iter().zip(&self.nodes) {
            let local = place.matrix();
            let world = node
                .parent
                .map_or(local, |parent| self.worlds[parent] * local);
            self.worlds.push(world);
        }
    }

    /// [`Pose::joints`] of a skin of the rig last posed.
    pub fn joints(&self, skin: &Skin) -> Vec<Mat4> {
        skin.joints
            .iter()
            .zip(&skin.inverse_binds)
            .map(|(&node, bind)| self.worlds[node] * bind)
            .collect()
    }
}

/// Turns a model, whose entity is placed by `matrix`, to face `facing`, which is
/// horizontal and of the world.
fn turned(rig: &Rig, matrix: Mat4, facing: Vec3) -> Mat4 {
    // As glTF says that a model looks.
    let front = front(&rig.nodes, &rig.bones).unwrap_or(Vec3::Z);
    let local = matrix.inverse().transform_vector3(facing).with_y(0.0);
    let Some(local) = local.try_normalize() else {
        return Mat4::IDENTITY;
    };
    let sin = front.z * local.x - front.x * local.z;
    Mat4::from_rotation_y(sin.atan2(front.dot(local)))
}

/// Takes a node `weight` of the way to another.
fn mix(below: &mut Placement, above: &Placement, weight: f32) {
    below.translation = below.translation.lerp(above.translation, weight);
    below.rotation = below.rotation.slerp(above.rotation, weight);
    below.scale = below.scale.lerp(above.scale, weight);
}

fn rest(nodes: &mut Vec<Placement>, rig: &Rig) {
    nodes.clear();
    nodes.extend(rig.nodes.iter().map(|node| node.rest));
}

/// The skins of a model at rest, for [`Scene::poses`](quilha_render::Scene::poses):
/// where the instances of [`upload_model`](crate::upload_model) look for them.
pub fn rest_poses(model: &Model) -> Vec<Pose> {
    let Some(rig) = Rig::of(model) else {
        return Vec::new();
    };
    let mut poser = Poser::default();
    rest(&mut poser.nodes, &rig);
    poser.connect(&rig);
    let joints = rig.skins.iter().map(|skin| poser.joints(skin));
    joints.map(|joints| Pose { key: 0, joints }).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use glam::Quat;
    use quilha_assets::{Channel, Values};
    use quilha_core::FIXED_DT;
    use quilha_render::{Gpu, OffscreenTarget, RenderError, Renderer, RgbaImage, Scene, View};
    use serde_json::{Value, json};

    use super::*;
    use crate::scene::{Document, SceneApp, remember_places};
    use crate::{App, Input};

    /// The angle of the bent figure, in radians.
    const BEND: f32 = -1.2;
    /// Where the skeleton is in the model.
    const AWAY: Vec3 = Vec3::new(0.25, 0.0, 0.0);

    /// A GLB with a wall of tiles of four colors, 2 m tall, whose upper half
    /// turns around the middle. Its clips are `stand`, with a single key, and
    /// `bend`, which goes to [`BEND`] in 1 s and comes back in another. With
    /// `modeled`, the wall has no skeleton and is already bent by that angle.
    pub(crate) fn figure(modeled: Option<f32>) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let (mut views, mut accessors) = (Vec::new(), Vec::new());
        let mut accessor = |floats: &[f32], kind: &str, width: usize| {
            views.push(json!({
                "buffer": 0, "byteOffset": bin.len(), "byteLength": floats.len() * 4,
            }));
            bin.extend(floats.iter().flat_map(|number| number.to_le_bytes()));
            accessors.push(json!({
                "bufferView": views.len() - 1, "componentType": 5126, "type": kind,
                "count": floats.len() / width,
            }));
            accessors.len() - 1
        };
        let mut primitives = Vec::new();
        for color in 0..4 {
            let (mut positions, mut normals) = (Vec::new(), Vec::new());
            let (mut joints, mut weights) = (Vec::new(), Vec::new());
            for (x, y) in (0..8).flat_map(|x| (0..16).map(move |y| (x, y))) {
                if (x * 5 + y * 3) % 4 != color {
                    continue;
                }
                for (dx, dy) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                    let point = Vec3::new((x + dx) as f32 - 4.0, (y + dy) as f32, 0.0) / 8.0;
                    let top = if y >= 8 { 1.0 } else { 0.0 };
                    let turn = Quat::from_rotation_z(modeled.unwrap_or(0.0) * top);
                    let place = match modeled {
                        Some(_) => AWAY + Vec3::Y + turn * (point - Vec3::Y),
                        None => point,
                    };
                    positions.extend(place.to_array());
                    normals.extend([0.0, 0.0, 1.0]);
                    joints.push([0_u8, 1, 0, 0]);
                    weights.extend([1.0 - top, top, 0.0, 0.0]);
                }
            }
            let mut attributes = json!({
                "POSITION": accessor(&positions, "VEC3", 3),
                "NORMAL": accessor(&normals, "VEC3", 3),
            });
            if modeled.is_none() {
                // Bytes, in the same buffer as if they were floats.
                let bytes: Vec<f32> = joints.iter().map(|&j| f32::from_le_bytes(j)).collect();
                let index = accessor(&bytes, "SCALAR", 1);
                attributes["JOINTS_0"] = json!(index);
                attributes["WEIGHTS_0"] = json!(accessor(&weights, "VEC4", 4));
            }
            primitives.push(json!({"attributes": attributes, "material": color}));
        }
        let colors = [
            [0.9, 0.1, 0.1],
            [0.1, 0.8, 0.1],
            [0.1, 0.2, 0.9],
            [0.9, 0.9, 0.9],
        ];
        let materials: Vec<Value> = colors
            .iter()
            .map(|[r, g, b]| {
                json!({"doubleSided": true, "pbrMetallicRoughness": {
                    "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0,
                }})
            })
            .collect();
        let mut doc = json!({
            "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}], "meshes": [{"primitives": primitives}],
            "materials": materials,
        });
        if modeled.is_none() {
            let column = |y: f32| Mat4::from_translation(Vec3::Y * y).to_cols_array();
            let binds = accessor(&[column(0.0), column(-1.0)].concat(), "MAT4", 16);
            let times = accessor(&[0.0, 1.0, 2.0], "SCALAR", 1);
            let turn = |angle| Quat::from_rotation_z(angle).to_array();
            let turns = accessor(&[turn(0.0), turn(BEND), turn(0.0)].concat(), "VEC4", 4);
            let start = accessor(&[0.0], "SCALAR", 1);
            let still = accessor(&turn(0.0), "VEC4", 4);
            let clip = |name: &str, times: usize, values: usize| {
                json!({
                    "name": name, "samplers": [{"input": times, "output": values}],
                    "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}],
                })
            };
            doc["scenes"] = json!([{"nodes": [0, 1]}]);
            doc["nodes"] = json!([
                {"mesh": 0, "skin": 0},
                {"name": "base", "translation": AWAY.to_array(), "children": [2]},
                {"name": "top", "translation": [0, 1, 0]},
            ]);
            doc["skins"] = json!([{"joints": [1, 2], "inverseBindMatrices": binds}]);
            doc["animations"] = json!([clip("stand", start, still), clip("bend", times, turns)]);
        }
        for primitive in doc["meshes"][0]["primitives"].as_array().unwrap() {
            if let Some(joints) = primitive["attributes"]["JOINTS_0"].as_u64() {
                let joints = &mut accessors[joints as usize];
                joints["componentType"] = json!(5121);
                joints["type"] = json!("VEC4");
            }
        }
        doc["bufferViews"] = json!(views);
        doc["accessors"] = json!(accessors);
        doc["buffers"] = json!([{"byteLength": bin.len()}]);

        let mut text = doc.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        glb.extend(2_u32.to_le_bytes());
        glb.extend(((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
        for (kind, chunk) in [(b"JSON", text), (b"BIN\0", bin)] {
            glb.extend((chunk.len() as u32).to_le_bytes());
            glb.extend(kind);
            glb.extend(chunk);
        }
        glb
    }

    /// A folder with `figure.glb`, removed at the end.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let name = format!("quilha-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("figure.glb"), figure(None)).unwrap();
            Self(folder)
        }

        /// Saves the clip `bend` of the figure as `moves.clip`, under this name.
        pub(crate) fn write_moves(&self, name: &str) {
            let mut set = quilha_assets::load_clips(&self.0.join("figure.glb")).unwrap();
            set.clips.retain(|clip| clip.name == "bend");
            set.clips[0].name = name.to_owned();
            let bytes = quilha_assets::write_clips(&set).unwrap();
            std::fs::write(self.0.join("moves.clip"), bytes).unwrap();
        }

        /// Writes and opens a scene of these entities.
        pub(crate) fn scene(&self, entities: &str) -> Document {
            let path = self.0.join("scene.ron");
            let text = format!("(version: 1, entities: [{entities}])");
            std::fs::write(&path, text).unwrap();
            Document::open(&path).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn gpu() -> Option<Gpu> {
        match Gpu::headless() {
            Ok(gpu) => Some(gpu),
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    fn channel(node: usize, times: &[f32], values: Values, steps: bool) -> Channel {
        let times = times.to_vec();
        Channel {
            node,
            times,
            values,
            steps,
        }
    }

    /// A node under another, moved along X by `there`, from 0 to 2 and back in 2
    /// s, and by `high`, which stays at 10. `jump` has steps, and `still` holds
    /// both nodes at a single key.
    fn rig() -> Rig {
        let rest = Placement {
            translation: Vec3::Y,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let xs = |xs: &[f32]| Values::Translation(xs.iter().map(|&x| Vec3::X * x).collect());
        let clip = |name: &str, channel: Channel| Clip {
            name: name.to_owned(),
            duration: *channel.times.last().unwrap(),
            channels: vec![channel],
        };
        Rig {
            nodes: vec![
                Node {
                    name: String::new(),
                    parent: None,
                    rest,
                },
                Node {
                    name: String::new(),
                    parent: Some(0),
                    rest,
                },
            ],
            skins: vec![Skin {
                joints: vec![1],
                inverse_binds: vec![Mat4::from_translation(Vec3::Z)],
            }],
            bones: Bones::default(),
            clips: HashMap::from([
                (
                    String::new(),
                    Arc::from([
                        clip(
                            "there",
                            channel(1, &[0.0, 1.0, 2.0], xs(&[0.0, 2.0, 0.0]), false),
                        ),
                        clip("high", channel(1, &[0.0, 1.0], xs(&[10.0, 10.0]), false)),
                        clip("jump", channel(1, &[0.5, 1.0], xs(&[3.0, 4.0]), true)),
                        clip("still", channel(1, &[0.0], xs(&[7.0]), false)),
                    ]),
                ),
                (
                    "other.clip".to_owned(),
                    Arc::from([clip("there", channel(1, &[0.0], xs(&[20.0]), false))]),
                ),
            ]),
        }
    }

    fn playing(clip: &str) -> Animation {
        Animation {
            clip: clip.to_owned(),
            ..Default::default()
        }
    }

    /// Where the second node is, along X.
    fn x(world: &World, entity: Entity, alpha: f32) -> f32 {
        let (mut poser, rig) = (Poser::default(), rig());
        poser.pose(&rig, world, entity, Mat4::IDENTITY, alpha);
        poser.joints(&rig.skins[0])[0].w_axis.x
    }

    #[track_caller]
    fn close(found: f32, expected: f32) {
        assert!((found - expected).abs() < 1e-4, "{found} is not {expected}");
    }

    #[test]
    fn a_joint_is_under_its_parents_and_its_bind() {
        let mut world = World::new();
        let entity = world.spawn(playing("still")).id();
        let (mut poser, rig) = (Poser::default(), rig());
        let mut place = |world: &World| {
            poser.pose(&rig, world, entity, Mat4::IDENTITY, 1.0);
            poser.joints(&rig.skins[0])[0].w_axis.truncate()
        };
        // The clip replaces the place at rest of the second node only.
        assert_eq!(place(&world), Vec3::new(7.0, 1.0, 1.0));
        world.entity_mut(entity).remove::<Animation>();
        assert_eq!(place(&world), Vec3::new(0.0, 2.0, 1.0));
    }

    #[test]
    fn keys_are_joined_or_held() {
        let rig = rig();
        for (name, time, expected) in [
            ("there", 0.25, 0.5),
            ("there", 1.0, 2.0),
            ("there", 1.75, 0.5),
            ("there", 9.0, 0.0),
            ("jump", 0.1, 3.0),
            ("jump", 0.99, 3.0),
            ("jump", 1.0, 4.0),
            ("still", 0.0, 7.0),
            ("still", 5.0, 7.0),
        ] {
            let mut nodes = Vec::new();
            rest(&mut nodes, &rig);
            rig.clip("", name).unwrap().apply(&mut nodes, time);
            assert_eq!(nodes[1].translation.x, expected, "{name} at {time}");
        }
    }

    #[test]
    fn clips_start_over_without_a_jump_or_hold_their_end() {
        let mut world = World::new();
        let looped = world.spawn(playing("there")).id();
        let half = Animation {
            speed: 0.25,
            repeat: false,
            ..playing("there")
        };
        let held = world.spawn(half).id();
        let mut before = x(&world, looped, 1.0);
        assert_eq!(before, 0.0);
        for step in 1..=300 {
            advance(&mut world, FIXED_DT);
            let now = x(&world, looped, 1.0);
            assert!((now - before).abs() < 0.04, "{before} to {now} at {step}");
            before = now;
            if step == 90 {
                close(now, 1.0);
                close(x(&world, held, 1.0), 0.75);
            }
        }
        close(before, 2.0);
        for _ in 0..300 {
            advance(&mut world, FIXED_DT);
        }
        assert_eq!(x(&world, held, 1.0), 0.0);
        assert_eq!(rig().clip("", "").unwrap().name, "there");
    }

    #[test]
    fn halfway_through_a_fade_the_pose_is_the_average_and_both_move() {
        let mut world = World::new();
        let slow = Animation {
            fade: 0.5,
            ..playing("there")
        };
        let entity = world.spawn(slow).id();
        advance(&mut world, 0.25);
        world.get_mut::<Animation>(entity).unwrap().clip = "high".to_owned();
        // Not before the next step.
        close(x(&world, entity, 1.0), 0.5);
        advance(&mut world, 0.25);
        close(x(&world, entity, 1.0), (1.0 + 10.0) / 2.0);
        advance(&mut world, 0.25);
        close(x(&world, entity, 1.0), 10.0);
        advance(&mut world, 0.25);
        assert_eq!(world.get::<Playing>(entity).unwrap().layers.len(), 1);

        let mut animation = world.get_mut::<Animation>(entity).unwrap();
        (animation.clip, animation.fade) = ("still".to_owned(), 0.0);
        advance(&mut world, FIXED_DT);
        close(x(&world, entity, 1.0), 7.0);
    }

    /// Files may have clips with the same name.
    #[test]
    fn changing_only_the_file_fades_too() {
        let mut world = World::new();
        let slow = Animation {
            fade: 0.5,
            ..playing("still")
        };
        let entity = world.spawn(slow).id();
        advance(&mut world, 0.25);
        let mut animation = world.get_mut::<Animation>(entity).unwrap();
        (animation.file, animation.clip) = ("other.clip".to_owned(), String::new());
        advance(&mut world, 0.25);
        close(x(&world, entity, 1.0), (7.0 + 20.0) / 2.0);
        world.get_mut::<Animation>(entity).unwrap().file = String::new();
        world.get_mut::<Animation>(entity).unwrap().clip = "still".to_owned();
        advance(&mut world, 0.5);
        close(x(&world, entity, 1.0), 7.0);
        assert_eq!(
            rig().names_without("other.clip", "still").unwrap(),
            ["there"]
        );
        assert_eq!(rig().names_without("missing.clip", "still"), None);
    }

    #[test]
    fn changing_clips_during_a_fade_does_not_jump() {
        let mut world = World::new();
        let entity = world.spawn(playing("there")).id();
        let mut before = x(&world, entity, 1.0);
        for step in 0..120 {
            if step % 7 == 3 {
                let clip = ["high", "there", "still"][step / 7 % 3];
                world.get_mut::<Animation>(entity).unwrap().clip = clip.to_owned();
            }
            advance(&mut world, FIXED_DT);
            // Up to two fades at once, each of at most 10 in 15 steps.
            let now = x(&world, entity, 1.0);
            assert!((now - before).abs() < 1.4, "{before} to {now} at {step}");
            // What was drawn is where the next drawing starts from.
            close(x(&world, entity, 0.0), before);
            before = now;
            let layers = world.get::<Playing>(entity).unwrap().layers.len();
            assert!(layers <= MAX_LAYERS, "{layers}");
        }
    }

    #[test]
    fn poses_are_drawn_between_two_steps_and_wait_in_a_pause() {
        let mut world = World::new();
        let twice = Animation {
            speed: 2.0,
            ..playing("there")
        };
        let entity = world.spawn(twice).id();
        advance(&mut world, 0.1);
        advance(&mut world, 0.1);
        for (alpha, expected) in [(0.0, 0.4), (0.5, 0.6), (1.0, 0.8)] {
            close(x(&world, entity, alpha), expected);
        }
        remember_places(&mut world);
        for alpha in [0.0, 0.5, 1.0] {
            close(x(&world, entity, alpha), 0.8);
        }
    }

    #[test]
    fn an_animation_put_back_starts_over() {
        let mut world = World::new();
        let entity = world.spawn(playing("there")).id();
        advance(&mut world, 0.5);
        let animation = world.entity_mut(entity).take::<Animation>().unwrap();
        advance(&mut world, 0.5);
        world.entity_mut(entity).insert(animation);
        assert_eq!(x(&world, entity, 1.0), 0.0);
        advance(&mut world, 0.25);
        close(x(&world, entity, 1.0), 0.5);
    }

    const SIZE: u32 = 192;
    const STAGE: &str = r#"
        (id: "camera", components: [Transform(position: (0.4, 1.0, 3.0)), Camera()]),
        (id: "floor", components: [Transform(scale: (9.0, 1.0, 9.0)), Shape(Plane)]),
    "#;

    fn drawn(app: &SceneApp) -> &Scene {
        match app.view() {
            View::Scene(scene) => scene,
            View::Triangle => panic!("a scene app shows a scene"),
        }
    }

    fn still(gpu: &Gpu, renderer: &mut Renderer, scene: &Scene) -> RgbaImage {
        let target = OffscreenTarget::new(gpu, SIZE, SIZE).unwrap();
        target.capture(gpu, renderer, View::Scene(scene)).unwrap()
    }

    /// Average difference per channel.
    fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
        let pairs = a.iter().zip(b.iter());
        let sum: u32 = pairs.map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
        sum as f32 / (SIZE * SIZE * 3) as f32
    }

    #[test]
    fn a_figure_is_drawn_bent_by_its_clip() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("bent");
        for (name, angle) in [("modeled.glb", BEND), ("straight.glb", 0.0)] {
            std::fs::write(folder.0.join(name), figure(Some(angle))).unwrap();
        }
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let mut draw = |components: &str| {
            let place = "Transform(position: (0.2, 0.0, -0.5), rotation: (0.0, 20.0, 0.0))";
            let text = format!("{STAGE} (id: \"it\", components: [{place}, {components}]),");
            let mut app = SceneApp::from_document("Test", &folder.scene(&text));
            app.load(&gpu, &mut renderer).unwrap();
            for _ in 0..60 {
                app.update(&Input::default(), FIXED_DT);
            }
            still(&gpu, &mut renderer, drawn(&app))
        };
        let bent = draw("Model(path: \"figure.glb\"), Animation(clip: \"bend\")");
        let modeled = draw("Model(path: \"modeled.glb\")");
        let resting = draw("Model(path: \"figure.glb\")");
        let straight = draw("Model(path: \"straight.glb\")");
        let (error, effect) = (difference(&bent, &modeled), difference(&bent, &straight));
        assert!(error < 0.05 && effect > 2.0, "bent: {error}, {effect}");
        let error = difference(&resting, &straight);
        assert!(error < 0.05, "at rest: {error}");
    }

    /// The history of a moving figure is only found where the previous pose had
    /// it: otherwise its tiles blur or shimmer.
    #[test]
    fn a_figure_brings_its_history_along() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("history");
        let text = format!(
            "{STAGE} (id: \"it\", components: [Model(path: \"figure.glb\"), \
             Animation(clip: \"bend\")]),"
        );
        let document = folder.scene(&text);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let mut film = |known: bool| {
            let mut app = SceneApp::from_document("Test", &document);
            app.load(&gpu, &mut renderer).unwrap();
            let target = OffscreenTarget::new(&gpu, SIZE, SIZE).unwrap();
            let mut last = None;
            let mut keys = Vec::new();
            for _ in 0..20 {
                app.update(&Input::default(), FIXED_DT);
                let mut scene = drawn(&app).clone();
                assert_eq!(scene.meshes.len(), 4);
                assert!(scene.meshes.iter().all(|mesh| mesh.pose == Some(0)));
                keys.extend(scene.poses.iter().map(|pose| pose.key));
                if !known {
                    scene.poses[0].key = 0;
                }
                let view = View::Scene(&scene);
                last = Some(target.frame(&gpu, &mut renderer, view).unwrap());
            }
            assert_eq!(keys.len(), 20);
            assert!(keys[0] != 0 && keys.iter().all(|&key| key == keys[0]));
            let expected = still(&gpu, &mut renderer, drawn(&app));
            difference(&last.unwrap(), &expected)
        };
        let (known, unknown) = (film(true), film(false));
        assert!(unknown > 1.6 * known, "{known}, {unknown}");
    }

    #[test]
    fn a_clip_of_another_file_moves_the_figure_the_same() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("moves");
        folder.write_moves("nod");
        let document = folder.scene(
            r#"(id: "a", components: [Model(path: "figure.glb"), Animation(clip: "bend")]),
               (id: "b", components: [Model(path: "figure.glb"), Animation(file: "moves.clip")]),
               (id: "c", components: [Model(path: "figure.glb"), Animation(file: "moves.clip")]),"#,
        );
        let mut app = SceneApp::from_document("Test", &document);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        app.load(&gpu, &mut renderer).unwrap();
        app.update(&Input::default(), 0.5);
        let poses = &drawn(&app).poses;
        for (a, b) in poses[0].joints.iter().zip(&poses[1].joints) {
            assert!(a.abs_diff_eq(*b, 1e-3), "{a} and {b}");
        }
        assert_eq!(poses[1].joints, poses[2].joints);
        let entity = app.entity("b").unwrap();
        let animation = app.world().get::<Animation>(entity).unwrap();
        assert_eq!(app.clip_name(entity, animation), "nod");
    }

    #[test]
    fn each_figure_has_its_own_pose() {
        let Some(gpu) = gpu() else {
            return;
        };
        let folder = Folder::new("two");
        let document = folder.scene(
            r#"(id: "a", components: [Model(path: "figure.glb"), Animation(clip: "bend")]),
               (id: "b", components: [Model(path: "figure.glb"), Animation(clip: "nod")]),"#,
        );
        let mut app = SceneApp::from_document("Test", &document);
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        app.load(&gpu, &mut renderer).unwrap();
        app.update(&Input::default(), 0.5);
        let scene = drawn(&app);
        let poses: Vec<_> = scene.meshes.iter().map(|mesh| mesh.pose.unwrap()).collect();
        assert_eq!(poses, [0, 0, 0, 0, 1, 1, 1, 1]);
        assert_ne!(scene.poses[0].key, scene.poses[1].key);
        assert_ne!(scene.poses[0].joints, scene.poses[1].joints);
        // Without the clip, as with `upload_model` alone.
        let model = quilha_assets::load_gltf(&folder.0.join("figure.glb")).unwrap();
        assert_eq!(scene.poses[1].joints, rest_poses(&model)[0].joints);
        assert_eq!(rest_poses(&Model::default()), []);
    }
}
