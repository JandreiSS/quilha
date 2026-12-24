//! Loads 3D assets into plain CPU data. It knows nothing about the GPU: the
//! caller turns a [`Model`] into renderer resources.
//!
//! Files are untrusted input: a broken or hostile file gives an [`AssetError`],
//! never a panic or an unbounded allocation.

mod accessor;
mod error;
mod fingerprint;
mod gltf_import;
mod material;
mod mesh;
mod scene;
mod source;

use std::path::Path;

pub use error::AssetError;
pub use glam::{Mat4, Vec2, Vec3, Vec4};
pub use image::RgbaImage;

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
}

impl Model {
    /// Corners of a world-space box around all instances. It can be larger than
    /// needed around rotated ones.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        // Once per primitive: a tiny file can place a huge one many times.
        let boxes: Vec<_> = self
            .primitives
            .iter()
            .map(|primitive| bounds(primitive.positions.iter().copied()))
            .collect();
        bounds(self.instances.iter().flat_map(|instance| {
            let local = boxes.get(instance.primitive).copied().flatten();
            local
                .into_iter()
                .flat_map(corners)
                .map(|corner| instance.transform.transform_point3(corner))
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
    pub transform: Mat4,
}

/// An indexed triangle list, counterclockwise. The three vertex arrays have the
/// same length and none of the arrays is empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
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
