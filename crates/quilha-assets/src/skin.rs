//! Skeletons: the nodes that move a mesh, and how much each one moves it.

use std::collections::HashMap;

use glam::{Mat3, Mat4, Quat, Vec3};
use gltf::json::accessor::Type;
use gltf::json::mesh::{Primitive as Source, Semantic};
use gltf::json::validation::Checked;
use gltf::json::{Root, scene, skin};

use crate::accessor::Buffers;
use crate::error::{Fail, malformed, unsupported};
use crate::gltf_import::MAX_NAME;
use crate::mesh::F32_ONLY;
use crate::scene::{Placed, affine, components};
use crate::{Bounds, Primitive};

pub(crate) const MAX_JOINTS: usize = 1024;
/// Joints of all skinned instances together: a tiny file can place a large
/// skeleton many times.
pub(crate) const MAX_TOTAL_JOINTS: usize = 1 << 20;

/// The joints that move a vertex, as indices to [`Skin::joints`]. The weights
/// add up to 1; a joint without weight is 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Influence {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// A joint, or what a joint is attached to.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// As in the file. It may be empty or repeated.
    pub name: String,
    /// Always comes before this node in [`Model::nodes`](crate::Model::nodes).
    pub parent: Option<usize>,
    /// Relative to the parent, when no clip moves the node.
    pub rest: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Placement {
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    fn of(node: &scene::Node) -> Result<Self, Fail> {
        let Some(matrix) = node.matrix else {
            let (scale, rotation, translation) = components(node)?;
            return Ok(Self {
                translation,
                rotation,
                scale,
            });
        };
        let matrix = affine(&matrix, "a node matrix")?;
        let columns = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|c| c.truncate());
        let [Some(x), Some(y), Some(z)] = columns.map(|c| c.try_normalize()) else {
            return Err(malformed("the matrix of a joint has no inverse"));
        };
        if [x.dot(y), y.dot(z), z.dot(x)]
            .iter()
            .any(|d| d.abs() > 1e-3)
        {
            return Err(malformed("the matrix of a joint is sheared"));
        }
        // A rotation cannot mirror, so a mirrored matrix gets a negative scale.
        let side = if x.cross(y).dot(z) < 0.0 { -1.0 } else { 1.0 };
        let [sx, sy, sz] = columns.map(|c| c.length());
        Ok(Self {
            translation: matrix.w_axis.truncate(),
            rotation: Quat::from_mat3(&Mat3::from_cols(x * side, y, z)).normalize(),
            scale: Vec3::new(sx * side, sy, sz),
        })
    }
}

/// Bends a mesh. The matrix of a joint is the world matrix of its node times its
/// inverse bind; a vertex goes to the weighted average of where its joints take it.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// Indices to [`Model::nodes`](crate::Model::nodes).
    pub joints: Vec<usize>,
    /// One for each joint: from the mesh as modeled to the space of the joint.
    pub inverse_binds: Vec<Mat4>,
}

impl Skin {
    pub(crate) fn joint(&self, joint: usize, worlds: &[Mat4]) -> Mat4 {
        worlds[self.joints[joint]] * self.inverse_binds[joint]
    }
}

/// World matrices at rest.
pub(crate) fn worlds(nodes: &[Node]) -> Vec<Mat4> {
    let mut worlds: Vec<Mat4> = Vec::with_capacity(nodes.len());
    for node in nodes {
        let local = node.rest.matrix();
        worlds.push(node.parent.map_or(local, |parent| worlds[parent] * local));
    }
    worlds
}

/// A box for each joint, around the vertices that it moves.
pub(crate) fn joint_bounds(primitive: &Primitive) -> Vec<Option<Bounds>> {
    let mut boxes: Vec<Option<Bounds>> = vec![None; joint_count(&primitive.influences)];
    for (&point, influence) in primitive.positions.iter().zip(&primitive.influences) {
        for (&joint, &weight) in influence.joints.iter().zip(&influence.weights) {
            if weight > 0.0 {
                let slot = &mut boxes[usize::from(joint)];
                let (lo, hi) = slot.unwrap_or((point, point));
                *slot = Some((lo.min(point), hi.max(point)));
            }
        }
    }
    boxes
}

/// How many joints a skin needs for these influences.
pub(crate) fn joint_count(influences: &[Influence]) -> usize {
    influences
        .iter()
        .flat_map(|influence| influence.joints)
        .max()
        .map_or(0, |joint| usize::from(joint) + 1)
}

pub(crate) fn has_joints(primitive: &Source) -> bool {
    primitive
        .attributes
        .contains_key(&Checked::Valid(Semantic::Joints(0)))
}

/// Bones of a file, in a skin or not.
pub(crate) const MAX_NODES: usize = 1 << 16;
pub(crate) const MAX_DEPTH: usize = 1024;

/// The skins in use and the nodes they need.
#[derive(Default)]
pub(crate) struct Skeleton {
    pub(crate) nodes: Vec<Node>,
    pub(crate) skins: Vec<Skin>,
    /// From the indices of the file to the ones above.
    pub(crate) node_of: HashMap<usize, usize>,
    pub(crate) skin_of: HashMap<usize, usize>,
    /// How many are above each node.
    depths: Vec<usize>,
}

impl Skeleton {
    pub(crate) fn load(
        root: &Root,
        buffers: &mut Buffers,
        placed: &[Placed],
        // How many of the first nodes of the file are bones, in a skin or not.
        bones: usize,
    ) -> Result<Self, Fail> {
        let mut skeleton = Self::default();
        let mut used: Vec<&skin::Skin> = Vec::new();
        let mut total = 0;
        for node in placed.iter().map(|placed| placed.node) {
            let (Some(mesh), Some(index)) = (node.mesh, node.skin) else {
                continue;
            };
            let bent = root.get(mesh).map_or(0, |mesh| {
                mesh.primitives.iter().filter(|p| has_joints(p)).count()
            });
            if bent == 0 {
                tracing::warn!("a mesh has a skin but no joints in its vertices: it will not bend");
                continue;
            }
            let source = root
                .get(index)
                .ok_or_else(|| malformed(format!("skin {index} does not exist")))?;
            let count = source.joints.len();
            if count == 0 {
                return Err(malformed(format!("skin {index} has no joints")));
            }
            total += count * bent;
            if count > MAX_JOINTS || total > MAX_TOTAL_JOINTS {
                return Err(unsupported(format!(
                    "the model has too many joints (skin {index} has {count}, and the limit is \
                     {MAX_JOINTS}); simplify the skeleton"
                )));
            }
            skeleton.skin_of.entry(index.value()).or_insert_with(|| {
                used.push(source);
                used.len() - 1
            });
        }
        if used.is_empty() {
            return Ok(skeleton);
        }

        // The joints and everything above them, still with parents first.
        let position: HashMap<usize, usize> = placed
            .iter()
            .enumerate()
            .map(|(i, p)| (p.index, i))
            .collect();
        let mut needed: Vec<bool> = placed.iter().map(|place| place.index < bones).collect();
        for i in (0..placed.len()).rev().filter(|&i| placed[i].index < bones) {
            let mut next = placed[i].parent;
            while let Some(above) = next
                && !std::mem::replace(&mut needed[above], true)
            {
                next = placed[above].parent;
            }
        }
        for joint in used.iter().flat_map(|skin| &skin.joints) {
            let mut next = Some(*position.get(&joint.value()).ok_or_else(|| {
                malformed(format!("node {joint} is a joint but is not in the scene"))
            })?);
            while let Some(i) = next
                && !std::mem::replace(&mut needed[i], true)
            {
                next = placed[i].parent;
            }
        }
        for (i, place) in placed.iter().enumerate().filter(|&(i, _)| needed[i]) {
            debug_assert!(place.parent.is_none_or(|parent| parent < i));
            let parent = place
                .parent
                .and_then(|parent| skeleton.node_of.get(&placed[parent].index).copied());
            skeleton.push(place, parent)?;
        }

        for source in used {
            let joints: Vec<usize> = source
                .joints
                .iter()
                .filter_map(|joint| skeleton.node_of.get(&joint.value()).copied())
                .collect();
            let inverse_binds = inverse_binds(buffers, source)?;
            skeleton.skins.push(Skin {
                joints,
                inverse_binds,
            });
        }
        Ok(skeleton)
    }
}

impl Skeleton {
    /// Every node of the scene.
    pub(crate) fn take_all(&mut self, placed: &[Placed]) -> Result<(), Fail> {
        for place in placed {
            let parent = place
                .parent
                .map(|parent| self.node_of[&placed[parent].index]);
            self.push(place, parent)?;
        }
        Ok(())
    }

    fn push(&mut self, place: &Placed, parent: Option<usize>) -> Result<(), Fail> {
        let depth = parent.map_or(0, |parent| self.depths[parent] + 1);
        if self.nodes.len() == MAX_NODES || depth == MAX_DEPTH {
            return Err(unsupported(format!(
                "the skeleton has more than {MAX_NODES} bones or {MAX_DEPTH} in a row; simplify it"
            )));
        }
        self.depths.push(depth);
        let rest = Placement::of(place.node)?;
        let name = place.node.name.iter().flat_map(|name| name.chars());
        let name = name.take(MAX_NAME).collect();
        self.node_of.insert(place.index, self.nodes.len());
        self.nodes.push(Node { name, parent, rest });
        Ok(())
    }
}

fn inverse_binds(buffers: &mut Buffers, source: &skin::Skin) -> Result<Vec<Mat4>, Fail> {
    let count = source.joints.len();
    let Some(index) = source.inverse_bind_matrices else {
        return Ok(vec![Mat4::IDENTITY; count]);
    };
    let what = "inverseBindMatrices";
    let matrices = buffers.floats::<16>(index, what, Type::Mat4, &F32_ONLY, MAX_JOINTS)?;
    // The specification allows leftover ones.
    if matrices.len() < count {
        return Err(malformed(format!(
            "a skin has {count} joints but only {} inverse bind matrices",
            matrices.len()
        )));
    }
    matrices[..count]
        .iter()
        .map(|matrix| affine(matrix, "an inverse bind matrix"))
        .collect()
}
