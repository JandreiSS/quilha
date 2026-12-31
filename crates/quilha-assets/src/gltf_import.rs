//! Puts the document together: container, scene, primitives and materials.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use glam::Mat4;
use gltf::json::Root;
use gltf::json::mesh::Semantic;
use gltf::json::validation::Checked;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::accessor::Buffers;
use crate::bones::Bones;
use crate::error::{Fail, malformed, unsupported};
use crate::glb_write::FILE_VERSION;
use crate::material::{Materials, default_material};
use crate::mesh::Loader;
use crate::motion::{Motion, binds};
use crate::skin::{Skeleton, has_joints, joint_count, worlds};
use crate::source::{Resolver, external_file};
use crate::{Bounds, Instance, Model, animation, bounds, corners, scene};

pub(crate) const MAX_INSTANCES: usize = 1 << 20;
pub(crate) const MAX_NAME: usize = 256;
/// Largest JSON, not counting the files embedded in it. Parsed, it takes many
/// times more memory.
const MAX_JSON: usize = 128 << 20;
const MAX_FILES: usize = 1 << 16;

/// A primitive already in the model.
#[derive(Clone, Copy)]
struct Loaded {
    index: usize,
    bounds: Option<Bounds>,
    /// How many joints its skin must have.
    joints: usize,
}

pub(crate) fn import(bytes: &[u8], base: Option<&Path>) -> Result<Model, Fail> {
    let (json, bin) = container(bytes)?;
    let (json, animations) = prepare(json)?;
    let root = Root::from_slice(&json).map_err(bad_json)?;
    check_header(&root)?;

    let mut model = Model::default();
    let written = Written::of(&root)?;
    let mut buffers = Buffers::new(&root, bin, Resolver::new(base));
    let mut materials = Materials::default();
    // Loaded when first used, so that a leftover one cannot spoil the file.
    let mut loaded_materials: HashMap<usize, usize> = HashMap::new();

    let mut loader = Loader::default();
    // By mesh, primitive and whether a skin bends it.
    let mut loaded: HashMap<(usize, usize, bool), Loaded> = HashMap::new();
    let mut default = None;
    let (mut morphs, mut colors, mut more_joints) = (false, false, false);
    let placed = scene::flatten(&root)?;
    let skeleton = Skeleton::load(&root, &mut buffers, &placed, written.skeleton)?;
    let worlds = worlds(&skeleton.nodes);
    for placed in placed {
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
            let skin = placed
                .node
                .skin
                .filter(|_| has_joints(primitive))
                .and_then(|skin| skeleton.skin_of.get(&skin.value()).copied());
            let key = (mesh_index.value(), i, skin.is_some());
            let found = match loaded.get(&key) {
                Some(&found) => found,
                None => {
                    morphs |= primitive.targets.is_some();
                    colors |= primitive
                        .attributes
                        .keys()
                        .any(|k| matches!(k, Checked::Valid(Semantic::Colors(_))));
                    more_joints |= skin.is_some()
                        && primitive
                            .attributes
                            .contains_key(&Checked::Valid(Semantic::Joints(1)));
                    let built = loader.build(&mut buffers, primitive, skin.is_some())?;
                    let entry = Loaded {
                        index: model.primitives.len(),
                        bounds: bounds(built.positions.iter().copied()),
                        joints: joint_count(&built.influences),
                    };
                    model.primitives.push(built);
                    loaded.insert(key, entry);
                    entry
                }
            };
            // A skin already places the mesh: its node does not count.
            let (transform, bones) = match skin.map(|skin| &skeleton.skins[skin]) {
                Some(skin) => {
                    if found.joints > skin.joints.len() {
                        return Err(malformed(format!(
                            "a vertex uses joint {} of a skin with {}",
                            found.joints - 1,
                            skin.joints.len()
                        )));
                    }
                    let bones = (0..skin.joints.len()).map(|joint| skin.joint(joint, &worlds));
                    (Mat4::IDENTITY, bones.collect())
                }
                None => (placed.world, vec![placed.world]),
            };
            // Large but finite values can still overflow once transformed.
            let overflows = |matrix: &Mat4| {
                let mut corners = found.bounds.into_iter().flat_map(corners);
                corners.any(|corner| !matrix.transform_point3(corner).is_finite())
            };
            if bones.iter().any(overflows) {
                return Err(malformed("a transformed position overflows"));
            }
            let material = match primitive.material {
                Some(m) => match loaded_materials.get(&m.value()) {
                    Some(&found) => found,
                    None => {
                        let source = root
                            .get(m)
                            .ok_or_else(|| malformed(format!("material {m} does not exist")))?;
                        let material = materials.load(&root, &mut buffers, source, &mut model)?;
                        model.materials.push(material);
                        loaded_materials.insert(m.value(), model.materials.len() - 1);
                        model.materials.len() - 1
                    }
                },
                None => *default.get_or_insert_with(|| {
                    model.materials.push(default_material());
                    model.materials.len() - 1
                }),
            };
            model.instances.push(Instance {
                name: name.clone(),
                primitive: found.index,
                material,
                transform,
                skin,
            });
        }
    }

    if let Some(animations) = animations {
        if skeleton.nodes.is_empty() {
            tracing::warn!(
                "only skeletons can be animated: the animations of this model are ignored"
            );
        } else {
            model.clips = animation::load(&mut buffers, animations, &skeleton.node_of, MAX_NAME)?;
        }
    }
    model.nodes = skeleton.nodes;
    model.skins = skeleton.skins;

    for (present, what) in [
        (morphs, "morph targets"),
        (colors, "vertex colors"),
        (more_joints, "vertices with more than 4 joints"),
    ] {
        if present {
            tracing::warn!("this model has {what}, which are not supported yet and are ignored");
        }
    }
    if model.instances.is_empty() {
        tracing::warn!("the scene of this model has no meshes, so nothing will be drawn");
    }
    if materials.second_uv {
        tracing::warn!("maps that use a second UV map are not supported yet and are ignored");
    }
    if materials.blend {
        tracing::warn!("alphaMode BLEND is not supported yet; those materials are drawn opaque");
    }
    Ok(model)
}

/// Only the skeleton and the clips. Without a skin, every node of the scene is
/// taken for a bone.
pub(crate) fn motion(bytes: &[u8], base: Option<&Path>) -> Result<Motion, Fail> {
    let (json, bin) = container(bytes)?;
    let (json, animations) = prepare(json)?;
    let root = Root::from_slice(&json).map_err(bad_json)?;
    check_header(&root)?;
    let written = Written::of(&root)?;
    let mut buffers = Buffers::new(&root, bin, Resolver::new(base));
    let placed = scene::flatten(&root)?;
    let mut skeleton = Skeleton::load(&root, &mut buffers, &placed, written.skeleton)?;
    if skeleton.nodes.is_empty() {
        skeleton.take_all(&placed)?;
    }
    let clips = match animations {
        Some(list) => animation::load(&mut buffers, list, &skeleton.node_of, MAX_NAME)?,
        None => Vec::new(),
    };
    let bones = match written.bones {
        Some(bones) => {
            // From the nodes of the file to the ones above.
            let bones = bones.into_iter().map(|(bone, node)| {
                let node = skeleton.node_of.get(&node).copied();
                let node = node.ok_or_else(|| malformed("a bone is not in the scene"))?;
                Ok((bone, node))
            });
            Some(Bones::written(&bones.collect::<Result<_, Fail>>()?))
        }
        None => None,
    };
    Ok(Motion {
        binds: binds(skeleton.nodes.len(), &skeleton.skins),
        nodes: skeleton.nodes,
        clips,
        bones,
    })
}

/// What Quilha writes in `asset.extras` of the files that it makes.
#[derive(Default, serde::Deserialize)]
struct Written {
    /// Of a `.clip`.
    bones: Option<BTreeMap<String, usize>>,
    /// Of a model: how many of the first nodes are its skeleton, even if they are
    /// in no skin.
    #[serde(default)]
    skeleton: usize,
}

impl Written {
    fn of(root: &Root) -> Result<Self, Fail> {
        // Other programs may write anything there.
        let extras = root.asset.extras.as_ref();
        let extras = extras.and_then(|extras| serde_json::from_str::<Value>(extras.get()).ok());
        let Some(ours) = extras.and_then(|mut extras| Some(extras.get_mut("quilha")?.take()))
        else {
            return Ok(Self::default());
        };
        // Before the rest, which a newer version may write in another way.
        if ours["version"].as_u64() > Some(FILE_VERSION.into()) {
            return Err(unsupported(
                "it was made by a newer version of Quilha; update this one",
            ));
        }
        serde_json::from_value(ours).map_err(bad_json)
    }
}

/// The files of the buffers and images, used or not, read as [`import`] does.
pub(crate) fn external_files(bytes: &[u8], base: &Path) -> Result<Vec<PathBuf>, Fail> {
    let (json, _) = container(bytes)?;
    let (json, _) = prepare(json)?;
    let root = Root::from_slice(&json).map_err(bad_json)?;
    let buffers = root
        .buffers
        .iter()
        .filter_map(|buffer| buffer.uri.as_deref());
    let images = root.images.iter().filter_map(|image| image.uri.as_deref());
    buffers
        .chain(images)
        .filter_map(|uri| external_file(base, uri).transpose())
        .collect()
}

fn bad_json(error: impl std::fmt::Display) -> Fail {
    malformed(format!("bad JSON: {error}"))
}

/// Limits the document and works around valid files that the gltf crate
/// refuses: scenes without nodes, and animations of extensions. The animations
/// are taken out, to be read one by one.
fn prepare(json: &[u8]) -> Result<(Cow<'_, [u8]>, Option<&RawValue>), Fail> {
    let mut parts: BTreeMap<String, &RawValue> = serde_json::from_slice(json).map_err(bad_json)?;
    let mut size = 0;
    for (name, part) in &parts {
        // These can carry whole files, but must be few.
        if name == "buffers" || name == "images" {
            let files: Vec<&RawValue> = serde_json::from_str(part.get()).map_err(bad_json)?;
            if files.len() > MAX_FILES {
                return Err(unsupported(format!("the model has too many {name}")));
            }
        } else {
            size += part.get().len();
        }
    }
    if size > MAX_JSON {
        return Err(unsupported(
            "the description of the scene is too large; split the model",
        ));
    }

    let animations = parts.remove("animations");
    let mut scenes = None;
    if let Some(part) = parts.get("scenes")
        && let Ok(mut list) =
            serde_json::from_str::<Vec<serde_json::Map<String, serde_json::Value>>>(part.get())
        && list.iter().any(|scene| !scene.contains_key("nodes"))
    {
        for scene in &mut list {
            scene
                .entry("nodes")
                .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        }
        scenes = Some(serde_json::value::to_raw_value(&list).map_err(bad_json)?);
    }
    if animations.is_none() && scenes.is_none() {
        return Ok((Cow::Borrowed(json), None));
    }
    // Another variable, for it lives less than what `animations` borrows from.
    let mut rewritten = parts;
    if let Some(scenes) = &scenes {
        rewritten.insert("scenes".into(), scenes);
    }
    let rewritten = serde_json::to_vec(&rewritten).map_err(bad_json)?;
    Ok((Cow::Owned(rewritten), animations))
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
