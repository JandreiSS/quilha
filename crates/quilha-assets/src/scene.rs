//! The node hierarchy: which meshes are placed where.

use glam::{Mat4, Quat, Vec3, Vec4};
use gltf::json::{Index, Root, scene};

use crate::error::{Fail, malformed};

/// A node that has a mesh, with its world transform.
pub(crate) struct Placed<'a> {
    pub(crate) node: &'a scene::Node,
    pub(crate) world: Mat4,
}

/// Walks the default scene (else the first, else every root node) without
/// recursion, so that depth is not limited by the stack.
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
    let mut stack: Vec<_> = roots.iter().rev().map(|&i| (i, Mat4::IDENTITY)).collect();
    let mut placed = Vec::new();
    while let Some((index, parent)) = stack.pop() {
        let node = root
            .get(index)
            .ok_or_else(|| malformed(format!("node {index} does not exist")))?;
        if std::mem::replace(&mut visited[index.value()], true) {
            return Err(malformed(format!(
                "node {index} is reached twice: the hierarchy has a cycle or a node with two parents"
            )));
        }
        let world = parent * local(node)?;
        if !world.is_finite() {
            return Err(malformed(format!(
                "node {index} has an infinite or invalid transform"
            )));
        }
        if node.mesh.is_some() {
            placed.push(Placed { node, world });
        }
        stack.extend(node.children.iter().flatten().rev().map(|&c| (c, world)));
    }
    if scene.is_none() && visited.contains(&false) {
        return Err(malformed("the node hierarchy has a cycle"));
    }
    Ok(placed)
}

fn local(node: &scene::Node) -> Result<Mat4, Fail> {
    if let Some(matrix) = node.matrix {
        let matrix = Mat4::from_cols_array(&matrix);
        if !matrix.is_finite() || !matrix.row(3).abs_diff_eq(Vec4::W, 1e-4) {
            return Err(malformed("a node matrix is not a finite affine transform"));
        }
        return Ok(matrix);
    }
    let translation = Vec3::from(node.translation.unwrap_or([0.0; 3]));
    let scale = Vec3::from(node.scale.unwrap_or([1.0; 3]));
    let rotation = Vec4::from(node.rotation.unwrap_or_default().0);
    if !(translation.is_finite() && scale.is_finite() && rotation.is_finite()) {
        return Err(malformed("a node transform is infinite or not a number"));
    }
    let rotation = rotation
        .try_normalize()
        .map_or(Quat::IDENTITY, Quat::from_vec4);
    Ok(Mat4::from_scale_rotation_translation(
        scale,
        rotation,
        translation,
    ))
}
