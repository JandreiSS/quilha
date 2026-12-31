//! Loads 3D assets and images into plain CPU data. It knows nothing about the GPU: the
//! caller turns a [`Model`] into renderer resources.
//!
//! Files are untrusted input: a broken or hostile file gives an [`AssetError`],
//! never a panic or an unbounded allocation.

mod accessor;
mod adapt;
mod animation;
mod bones;
mod error;
#[cfg(feature = "fbx")]
mod fbx_import;
mod fingerprint;
mod gait;
mod glb_write;
mod gltf_import;
mod image;
mod material;
mod mesh;
mod motion;
pub mod recipe;
mod reduce;
mod scene;
mod skin;
mod source;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub use crate::image::{image_size, load_image};
pub use ::image::RgbaImage;
pub use adapt::{AdaptError, Adapted, Whose, adapt};
pub use animation::{Channel, Clip, Values};
pub use bones::{Bones, HumanBone, bones_path, load_bones};
pub use error::AssetError;
pub use fingerprint::Fingerprint;
pub use gait::{Gait, drift, front, gait};
pub use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
pub use glb_write::{write_clips, write_model};
#[cfg(feature = "fbx")]
pub use motion::load_motion;
pub use motion::{ClipSet, load_clips, parse_clips};
pub use reduce::{Reduction, reduce};
pub use skin::{Influence, Node, Placement, Skin};

/// Loads a `.gltf` or `.glb` file and the files it refers to.
pub fn load_gltf(path: &Path) -> Result<Model, AssetError> {
    let name = path.display().to_string();
    // Names the file in every warning about it.
    let _span = tracing::warn_span!("model", file = %name).entered();
    let bytes = source::read_file(path, source::MAX_BYTES).map_err(|cause| AssetError::Read {
        file: name.clone(),
        path: name.clone(),
        cause,
    })?;
    let base = path.parent().unwrap_or(Path::new(""));
    gltf_import::import(&bytes, Some(base)).map_err(|fail| fail.in_file(name))
}

/// Loads a `.gltf`, `.glb` or `.fbx` file, told apart by the extension, and the
/// files it refers to. It is for tools that turn an FBX into a GLB: scenes only
/// have the latter.
#[cfg(feature = "fbx")]
pub fn load_model(path: &Path) -> Result<Model, AssetError> {
    if !is_fbx(path) {
        return load_gltf(path);
    }
    let name = path.display().to_string();
    let _span = tracing::warn_span!("model", file = %name).entered();
    let bytes = source::read_file(path, source::MAX_BYTES).map_err(|cause| AssetError::Read {
        file: name.clone(),
        path: name.clone(),
        cause,
    })?;
    let base = path.parent().unwrap_or(Path::new(""));
    fbx_import::import(&bytes, Some(base)).map_err(|fail| fail.in_file(name))
}

/// Parses an FBX already in memory. `base` is the folder of its external images.
#[cfg(feature = "fbx")]
pub fn parse_fbx(bytes: &[u8], base: Option<&Path>) -> Result<Model, AssetError> {
    fbx_import::import(bytes, base).map_err(|fail| fail.in_file("<FBX in memory>".into()))
}

#[cfg(feature = "fbx")]
pub(crate) fn is_fbx(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("fbx"))
}

/// The files that loading `model` can open besides itself, without opening any:
/// each is the folder of `model` joined with a relative path, which may still
/// climb out of it with `..`. A file that does not exist is listed too.
pub fn referenced_files(model: &Path) -> Result<Vec<PathBuf>, AssetError> {
    let name = model.display().to_string();
    let bytes = source::read_file(model, source::MAX_BYTES).map_err(|cause| AssetError::Read {
        file: name.clone(),
        path: name.clone(),
        cause,
    })?;
    let base = model.parent().unwrap_or(Path::new(""));
    let mut files = gltf_import::external_files(&bytes, base).map_err(|fail| fail.in_file(name))?;
    // It is not required, so it is only there if it exists.
    let bones = bones_path(model);
    if bones.symlink_metadata().is_ok() {
        files.push(bones);
    }
    Ok(files)
}

/// Parses a glTF already in memory. `base` is the folder of its external files.
pub fn parse_gltf(bytes: &[u8], base: Option<&Path>) -> Result<Model, AssetError> {
    gltf_import::import(bytes, base).map_err(|fail| fail.in_file("<glTF in memory>".into()))
}

/// A scene flattened to a list of instances. Every index in it is valid.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub instances: Vec<Instance>,
    pub primitives: Vec<Primitive>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub images: Vec<RgbaImage>,
    /// The joints of the skins and what they are attached to, parents first.
    /// Empty without skins.
    pub nodes: Vec<Node>,
    pub skins: Vec<Skin>,
    /// How the nodes move. Empty without skins.
    pub clips: Vec<Clip>,
}

impl Model {
    /// A name for each of [`Self::materials`], no two of them equal: the one in the
    /// file, `material 3` for the third one without a name, and `Wood 2` for the
    /// second one called `Wood`.
    pub fn material_names(&self) -> Vec<String> {
        let mut taken = HashSet::new();
        let materials = (1..).zip(&self.materials);
        materials
            .map(|(number, material)| {
                let name = material.name.as_deref().map(str::trim);
                let name = name.filter(|name| !name.is_empty());
                let name = name.map_or_else(|| format!("material {number}"), str::to_owned);
                let others = (2..).map(|copy| format!("{name} {copy}"));
                let mut free = std::iter::once(name.clone()).chain(others);
                // There is always another number.
                let name = free
                    .find(|name| !taken.contains(name))
                    .unwrap_or(name.clone());
                taken.insert(name.clone());
                name
            })
            .collect()
    }

    /// Corners of a world-space box around all instances, with skins at rest. It
    /// can be larger than needed around rotated ones.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        // Once per primitive: a tiny file can place a huge one many times.
        let boxes: Vec<_> = self
            .primitives
            .iter()
            .map(|primitive| {
                if primitive.influences.is_empty() {
                    vec![bounds(primitive.positions.iter().copied())]
                } else {
                    skin::joint_bounds(primitive)
                }
            })
            .collect();
        let worlds = skin::worlds(&self.nodes);
        let worlds = &worlds;
        bounds(self.instances.iter().flat_map(|instance| {
            let skin = instance.skin.map(|skin| &self.skins[skin]);
            let boxes = boxes[instance.primitive].iter().enumerate();
            boxes.flat_map(move |(joint, local)| {
                // A bent vertex is an average of where its joints take it, so
                // it is inside of the box around their boxes.
                let matrix = match skin {
                    Some(skin) => skin.joint(joint, worlds),
                    None => instance.transform,
                };
                let corners = local.iter().copied().flat_map(corners);
                corners.map(move |corner| matrix.transform_point3(corner))
            })
        }))
    }
}

/// Smallest and largest corner.
pub(crate) type Bounds = (Vec3, Vec3);

/// Smallest and largest coordinates of `points`.
pub(crate) fn bounds(points: impl Iterator<Item = Vec3>) -> Option<Bounds> {
    points
        .map(|point| (point, point))
        .reduce(|(lo, hi), (point, _)| (lo.min(point), hi.max(point)))
}

pub(crate) fn corners((lo, hi): Bounds) -> impl Iterator<Item = Vec3> {
    (0..8).map(move |corner| {
        let pick = |bit, axis: usize| {
            if corner & bit == 0 {
                lo[axis]
            } else {
                hi[axis]
            }
        };
        Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2))
    })
}

/// One primitive placed in the world.
#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub name: Option<String>,
    pub primitive: usize,
    pub material: usize,
    /// World transform. A negative determinant (mirrored scale) flips the
    /// winding on screen; the primitive's indices are left as in the file.
    /// The identity with a skin, which places the mesh by itself.
    pub transform: Mat4,
    /// Index to [`Model::skins`]. Set exactly when the primitive has influences.
    pub skin: Option<usize>,
}

/// An indexed triangle list, counterclockwise. The vertex arrays have the same
/// length and none of the arrays is empty, except for the influences.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    /// What bends each vertex. Empty in a rigid primitive.
    pub influences: Vec<Influence>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Linear,
    Nearest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Texture {
    pub image: usize,
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    pub filter: Filter,
}

/// Metallic-roughness material. Colors are linear; `*_texture` index
/// [`Model::textures`].
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub name: Option<String>,
    pub base_color: Vec4,
    pub base_color_texture: Option<usize>,
    pub metallic: f32,
    pub roughness: f32,
    pub metallic_roughness_texture: Option<usize>,
    pub normal_texture: Option<usize>,
    pub normal_scale: f32,
    pub emissive: Vec3,
    pub emissive_texture: Option<usize>,
    pub alpha_cutoff: Option<f32>,
    pub double_sided: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_has_a_name_of_its_own() {
        let names = [None, Some("Wood"), Some("Wood"), Some("Wood 2"), Some(" ")];
        let materials = names.map(|name| Material {
            name: name.map(str::to_owned),
            ..material::default_material()
        });
        let model = Model {
            materials: materials.to_vec(),
            ..Model::default()
        };
        let expected = ["material 1", "Wood", "Wood 2", "Wood 2 2", "material 5"];
        assert_eq!(model.material_names(), expected);
    }
}
