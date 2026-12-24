//! Puts the document together: container, scene, primitives and materials.

use std::collections::HashMap;
use std::path::Path;

use glam::Vec3;
use gltf::json::Root;
use gltf::json::mesh::Semantic;
use gltf::json::validation::Checked;

use crate::accessor::Buffers;
use crate::error::{Fail, malformed, unsupported};
use crate::material::{Materials, default_material};
use crate::mesh::Budget;
use crate::source::Resolver;
use crate::{Instance, Model, mesh, scene};

const MAX_INSTANCES: usize = 1 << 20;
const MAX_NAME: usize = 256;

pub(crate) fn import(bytes: &[u8], base: Option<&Path>) -> Result<Model, Fail> {
    let (json, bin) = container(bytes)?;
    let root = Root::from_slice(json).map_err(|e| malformed(format!("bad JSON: {e}")))?;
    check_header(&root)?;

    let mut model = Model::default();
    let mut buffers = Buffers::new(&root, bin, Resolver::new(base));
    let mut materials = Materials::default();
    for material in &root.materials {
        let material = materials.load(&root, &mut buffers, material, &mut model)?;
        model.materials.push(material);
    }

    let mut budget = Budget::default();
    // Loaded primitives by (mesh, primitive), with their local bounds.
    let mut loaded: HashMap<(usize, usize), (usize, Vec3, Vec3)> = HashMap::new();
    let mut default = None;
    let (mut morphs, mut colors) = (false, false);
    for placed in scene::flatten(&root)? {
        let Some(mesh_index) = placed.node.mesh else {
            continue;
        };
        let source = root
            .get(mesh_index)
            .ok_or_else(|| malformed(format!("mesh {mesh_index} does not exist")))?;
        let name = placed.node.name.as_ref().or(source.name.as_ref());
        let name: Option<String> = name.map(|n| n.chars().take(MAX_NAME).collect());
        for (i, primitive) in source.primitives.iter().enumerate() {
            if model.instances.len() == MAX_INSTANCES {
                return Err(unsupported("the scene has too many mesh instances"));
            }
            let key = (mesh_index.value(), i);
            let (index, lo, hi) = match loaded.get(&key) {
                Some(&found) => found,
                None => {
                    morphs |= primitive.targets.is_some();
                    colors |= primitive
                        .attributes
                        .keys()
                        .any(|k| matches!(k, Checked::Valid(Semantic::Colors(_))));
                    let built = mesh::build(&mut buffers, primitive, &mut budget)?;
                    let (lo, hi) = built
                        .positions
                        .iter()
                        .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), &p| {
                            (lo.min(p), hi.max(p))
                        });
                    model.primitives.push(built);
                    let entry = (model.primitives.len() - 1, lo, hi);
                    loaded.insert(key, entry);
                    entry
                }
            };
            // Large but finite values can still overflow once transformed.
            let overflows = (0..8).any(|corner| {
                let pick = |bit: usize, axis: usize| {
                    if corner & bit == 0 {
                        lo[axis]
                    } else {
                        hi[axis]
                    }
                };
                let p = Vec3::new(pick(1, 0), pick(2, 1), pick(4, 2));
                !placed.world.transform_point3(p).is_finite()
            });
            if overflows {
                return Err(malformed("a transformed position overflows"));
            }
            let material = match primitive.material {
                Some(m) => {
                    if m.value() >= root.materials.len() {
                        return Err(malformed(format!("material {m} does not exist")));
                    }
                    m.value()
                }
                None => *default.get_or_insert_with(|| {
                    model.materials.push(default_material());
                    model.materials.len() - 1
                }),
            };
            model.instances.push(Instance {
                name: name.clone(),
                primitive: index,
                material,
                transform: placed.world,
            });
        }
    }

    for (present, what) in [
        (!root.skins.is_empty(), "skins"),
        (!root.animations.is_empty(), "animations"),
        (morphs, "morph targets"),
        (colors, "vertex colors"),
    ] {
        if present {
            tracing::warn!("this model has {what}, which are not supported yet and are ignored");
        }
    }
    if model.instances.is_empty() {
        tracing::warn!("the scene of this model has no meshes, so nothing will be drawn");
    }
    if materials.blend {
        tracing::warn!("alphaMode BLEND is not supported yet; those materials are drawn opaque");
    }
    Ok(model)
}

/// Splits a GLB into JSON and binary chunk; a `.gltf` is all JSON.
fn container(bytes: &[u8]) -> Result<(&[u8], Option<Vec<u8>>), Fail> {
    if !bytes.starts_with(b"glTF") {
        return Ok((bytes, None));
    }
    // The gltf crate underflows on a declared length shorter than the header.
    if let Some(&[a, b, c, d]) = bytes.get(8..12)
        && u32::from_le_bytes([a, b, c, d]) < 12
    {
        return Err(malformed("the GLB header declares an impossible length"));
    }
    let glb = gltf::binary::Glb::from_slice(bytes)
        .map_err(|e| malformed(format!("bad GLB container: {e}")))?;
    // Both chunks borrow from `bytes`.
    let json = match glb.json {
        std::borrow::Cow::Borrowed(json) => json,
        std::borrow::Cow::Owned(_) => return Err(malformed("bad GLB container")),
    };
    Ok((json, glb.bin.map(|bin| bin.into_owned())))
}

/// Extensions that add light or refine a material: without them the geometry is
/// still right. Blender requires the lights one in any file that has a light.
fn can_be_ignored(extension: &str) -> bool {
    extension == "KHR_lights_punctual"
        || (extension.starts_with("KHR_materials_")
            // This one replaces the whole material.
            && extension != "KHR_materials_pbrSpecularGlossiness")
}

fn check_header(root: &Root) -> Result<(), Fail> {
    if !root.asset.version.starts_with("2.") {
        return Err(unsupported(format!(
            "glTF version {}; export as glTF 2.0",
            root.asset.version
        )));
    }
    if let Some(name) = root
        .extensions_required
        .iter()
        .find(|name| !can_be_ignored(name))
    {
        let fix = match name.as_str() {
            "KHR_draco_mesh_compression" | "EXT_meshopt_compression" => {
                "export without compression"
            }
            "KHR_mesh_quantization" => "export without quantization",
            "KHR_texture_basisu" | "EXT_texture_webp" | "EXT_texture_avif" => {
                "export with PNG or JPEG textures"
            }
            "KHR_texture_transform" => "apply the texture transform to the UVs before exporting",
            _ => "export without that feature",
        };
        return Err(unsupported(format!(
            "the file requires the extension {name}; {fix}"
        )));
    }
    for name in &root.extensions_used {
        tracing::warn!("glTF extension {name} is not supported and is ignored");
    }
    Ok(())
}
