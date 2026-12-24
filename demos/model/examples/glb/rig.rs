//! Skeletons, the meshes they bend and their clips.

use quilha_engine::glam::{Quat, Vec3};
use serde_json::{Value, json};

use super::{Glb, Surface, floats};

/// At rest no joint is turned, so a place is enough.
pub struct Joint {
    pub name: &'static str,
    /// Comes before its children.
    pub parent: Option<usize>,
    /// From the origin of the model.
    pub at: Vec3,
}

/// Up to 4 joints and how much each one moves a vertex. Adds up to 1.
pub type Influence = [(u8, f32); 4];

#[derive(Default)]
pub struct Skinned {
    pub surface: Surface,
    /// One per vertex.
    pub influences: Vec<Influence>,
}

impl Skinned {
    pub fn append(&mut self, other: Self) {
        self.surface.append(other.surface);
        self.influences.extend(other.influences);
    }
}

/// How a joint is relative to its parent.
#[derive(Clone, Copy)]
pub struct Local {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl Joint {
    pub fn rest(&self, joints: &[Joint]) -> Local {
        let parent = self.parent.map_or(Vec3::ZERO, |parent| joints[parent].at);
        Local {
            translation: self.at - parent,
            rotation: Quat::IDENTITY,
        }
    }
}

impl Glb {
    pub fn skinned_mesh(&mut self, name: &str, parts: Vec<(usize, Skinned)>) -> usize {
        let mut influences = Vec::new();
        let mut surfaces = Vec::new();
        for (material, part) in parts {
            influences.push(part.influences);
            surfaces.push((material, part.surface));
        }
        let mesh = self.mesh(name, &surfaces);
        for (part, influences) in influences.iter().enumerate() {
            let count = influences.len();
            let joints: Vec<u8> = influences
                .iter()
                .flatten()
                .map(|(joint, _)| *joint)
                .collect();
            let joints = self.accessor(
                &joints,
                json!({ "componentType": 5121, "type": "VEC4", "count": count }),
            );
            let weights = self.accessor(
                &floats(influences.iter().flatten().map(|(_, weight)| *weight)),
                json!({ "componentType": 5126, "type": "VEC4", "count": count }),
            );
            let attributes = &mut self.meshes[mesh]["primitives"][part]["attributes"];
            attributes["JOINTS_0"] = joints.into();
            attributes["WEIGHTS_0"] = weights.into();
        }
        mesh
    }

    /// The joints must become the nodes from `first` on, as [`nodes`] writes
    /// them.
    pub fn skin(&mut self, joints: &[Joint], first: usize) -> usize {
        // Column by column, like all matrices of glTF.
        let binds = floats(joints.iter().flat_map(|joint| {
            let [x, y, z] = (-joint.at).to_array();
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0,
            ]
        }));
        let binds = self.accessor(
            &binds,
            json!({ "componentType": 5126, "type": "MAT4", "count": joints.len() }),
        );
        let nodes: Vec<usize> = (first..first + joints.len()).collect();
        self.skins.push(json!({
            "joints": nodes, "skeleton": first, "inverseBindMatrices": binds,
        }));
        self.skins.len() - 1
    }

    /// `poses` has the joints at evenly spaced times, the last one after
    /// `duration` seconds.
    pub fn clip(
        &mut self,
        name: &str,
        duration: f32,
        joints: &[Joint],
        poses: &[Vec<Local>],
        first: usize,
    ) {
        let last = (poses.len() - 1) as f32;
        let times = floats((0..poses.len()).map(|key| duration * key as f32 / last));
        let input = self.accessor(
            &times,
            json!({ "componentType": 5126, "type": "SCALAR", "count": poses.len(),
                    "min": [0.0], "max": [duration] }),
        );
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for (index, joint) in joints.iter().enumerate() {
            let rest = joint.rest(joints);
            let keys = || poses.iter().map(|pose| pose[index]);
            let mut channel = |path: &str, kind: &str, values: Vec<u8>, glb: &mut Self| {
                let output = glb.accessor(
                    &values,
                    json!({ "componentType": 5126, "type": kind, "count": poses.len() }),
                );
                samplers.push(json!({ "input": input, "output": output }));
                channels.push(json!({
                    "sampler": samplers.len() - 1,
                    "target": { "node": first + index, "path": path },
                }));
            };
            // What does not move keeps its place at rest.
            if keys().any(|key| key.translation != rest.translation) {
                let values = floats(keys().flat_map(|key| key.translation.to_array()));
                channel("translation", "VEC3", values, self);
            }
            if keys().any(|key| key.rotation != rest.rotation) {
                let mut before = Quat::IDENTITY;
                let values = floats(keys().flat_map(|key| {
                    // Of the two ways to write a rotation, the one next to the
                    // key before it.
                    let near = if before.dot(key.rotation) < 0.0 {
                        -key.rotation
                    } else {
                        key.rotation
                    };
                    before = near;
                    near.to_array()
                }));
                channel("rotation", "VEC4", values, self);
            }
        }
        self.animations
            .push(json!({ "name": name, "samplers": samplers, "channels": channels }));
    }
}

/// The node of each joint, when the first one is the node `first`.
pub fn nodes(joints: &[Joint], first: usize) -> Vec<Value> {
    joints
        .iter()
        .enumerate()
        .map(|(index, joint)| {
            let mut node = json!({
                "name": joint.name, "translation": joint.rest(joints).translation.to_array(),
            });
            let children: Vec<usize> = (0..joints.len())
                .filter(|&child| joints[child].parent == Some(index))
                .map(|child| first + child)
                .collect();
            if !children.is_empty() {
                node["children"] = children.into();
            }
            node
        })
        .collect()
}
