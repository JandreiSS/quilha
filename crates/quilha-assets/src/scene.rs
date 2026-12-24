//! The node hierarchy: which meshes are placed where.

use glam::{Mat4, Quat, Vec3, Vec4};
use gltf::json::{Index, Root, scene};

use crate::error::{Fail, malformed};

/// A node of the scene, with its world transform.
pub(crate) struct Placed<'a> {
    /// In the file.
    pub(crate) index: usize,
    /// Position in the list of [`flatten`], before this node.
    pub(crate) parent: Option<usize>,
    pub(crate) node: &'a scene::Node,
    pub(crate) world: Mat4,
}

/// Every node of the default scene (else of the first, else of the file), parents
/// first. Not recursive, so that depth is not limited by the stack.
pub(crate) fn flatten(root: &Root) -> Result<Vec<Placed<'_>>, Fail> {
    let scene = match root.scene {
        Some(index) => Some(
            root.get(index)
                .ok_or_else(|| malformed(format!("scene {index} does not exist")))?,
        ),
        None => root.scenes.first(),
    };
    let roots: Vec<Index<scene::Node>> = match scene {
        Some(scene) => scene.nodes.clone(),
        None => {
            let mut is_child = vec![false; root.nodes.len()];
            for child in root.nodes.iter().flat_map(|n| n.children.iter().flatten()) {
                if let Some(flag) = is_child.get_mut(child.value()) {
                    *flag = true;
                }
            }
            (0..root.nodes.len())
                .filter(|&i| !is_child[i])
                .map(|i| Index::new(i as u32))
                .collect()
        }
    };

    let mut visited = vec![false; root.nodes.len()];
    let mut stack: Vec<_> = roots
        .iter()
        .rev()
        .map(|&i| (i, None, Mat4::IDENTITY))
        .collect();
    let mut placed = Vec::new();
    while let Some((index, parent, above)) = stack.pop() {
        let node = root
            .get(index)
            .ok_or_else(|| malformed(format!("node {index} does not exist")))?;
        if std::mem::replace(&mut visited[index.value()], true) {
            return Err(malformed(format!(
                "node {index} is reached twice: the hierarchy has a cycle or a node with two parents"
            )));
        }
        let world = above * local(node)?;
        if !world.is_finite() {
            return Err(malformed(format!(
                "node {index} has an infinite or invalid transform"
            )));
        }
        let children = node.children.iter().flatten().rev();
        stack.extend(children.map(|&child| (child, Some(placed.len()), world)));
        placed.push(Placed {
            index: index.value(),
            parent,
            node,
            world,
        });
    }
    if scene.is_none() && visited.contains(&false) {
        return Err(malformed("the node hierarchy has a cycle"));
    }
    Ok(placed)
}

fn local(node: &scene::Node) -> Result<Mat4, Fail> {
    if let Some(matrix) = &node.matrix {
        return affine(matrix, "a node matrix");
    }
    let (scale, rotation, translation) = components(node)?;
    Ok(Mat4::from_scale_rotation_translation(
        scale,
        rotation,
        translation,
    ))
}

pub(crate) fn affine(matrix: &[f32; 16], what: &str) -> Result<Mat4, Fail> {
    let matrix = Mat4::from_cols_array(matrix);
    if !matrix.is_finite() || !matrix.row(3).abs_diff_eq(Vec4::W, 1e-4) {
        return Err(malformed(format!(
            "{what} is not a finite affine transform"
        )));
    }
    Ok(matrix)
}

/// Scale, rotation and translation of a node without a matrix.
pub(crate) fn components(node: &scene::Node) -> Result<(Vec3, Quat, Vec3), Fail> {
    let translation = Vec3::from(node.translation.unwrap_or([0.0; 3]));
    let scale = Vec3::from(node.scale.unwrap_or([1.0; 3]));
    let quaternion = Vec4::from(node.rotation.unwrap_or_default().0);
    if !(translation.is_finite() && scale.is_finite() && quaternion.is_finite()) {
        return Err(malformed("a node transform is infinite or not a number"));
    }
    Ok((scale, rotation(quaternion), translation))
}

/// Unit quaternion, or no rotation when there is no direction.
pub(crate) fn rotation(quaternion: Vec4) -> Quat {
    quaternion
        .try_normalize()
        .map_or(Quat::IDENTITY, Quat::from_vec4)
}
