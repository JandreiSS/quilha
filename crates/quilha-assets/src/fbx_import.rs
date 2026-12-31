//! FBX files, through `ufbx`, into the same model that a glTF gives.
//!
//! `ufbx` already turns the file to meters and `+Y` up, and works out pivots,
//! pre-rotations and the ways a bone can take the scale of its parent, so that
//! every node here is a plain translation, rotation and scale.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

use crate::animation::{MAX_CLIPS, MAX_KEYS};
use crate::error::{Fail, malformed, unsupported};
use crate::gltf_import::{MAX_INSTANCES, MAX_NAME};
use crate::material::Materials;
use crate::mesh::{MAX_INDICES, MAX_VERTICES, unit};
use crate::motion::{Motion, binds};
use crate::skin::{MAX_DEPTH, MAX_JOINTS, MAX_NODES, MAX_TOTAL_JOINTS, joint_count, worlds};
use crate::source::{MAX_BYTES, read_file};
use crate::{
    Bounds, Channel, Clip, Filter, Influence, Instance, Material, Model, Node, Placement,
    Primitive, Skin, Texture, Values, Wrap, bounds, corners,
};

/// Memory that `ufbx` may take for each of its two heaps.
const MAX_MEMORY: usize = 2 << 30;
/// Curves are sampled at this rate. Those that already have a key per frame,
/// as almost all files do, keep their own keys.
const SAMPLES: f64 = 60.0;

pub(crate) fn import(bytes: &[u8], base: Option<&Path>) -> Result<Model, Fail> {
    let scene = open(bytes)?;
    let skeleton = Skeleton::load(&scene)?;
    let mut model = Model {
        nodes: skeleton.nodes,
        skins: skeleton.skins,
        ..Model::default()
    };
    let mut builder = Builder {
        base,
        worlds: worlds(&model.nodes),
        model: &mut model,
        materials: Materials::default(),
        material_of: HashMap::new(),
        texture_of: HashMap::new(),
        default: None,
        parts: HashMap::new(),
        vertices: MAX_VERTICES,
        indices: MAX_INDICES,
    };
    for node in &scene.nodes {
        builder.place(node, &skeleton.bends)?;
    }
    if scene.blend_deformers.count > 0 {
        tracing::warn!("this model has morph targets, which are not supported yet");
    }
    if model.instances.is_empty() {
        tracing::warn!("this file has no meshes, so nothing will be drawn");
    }
    if !model.nodes.is_empty() {
        model.clips = clips(&scene, &skeleton.node_of)?;
    } else if scene.anim_curves.count > 0 {
        tracing::warn!("only skeletons can be animated: the animations of this model are ignored");
    }
    Ok(model)
}

/// Only the skeleton and the clips. Without a mesh, as in the files of clips of
/// Mixamo, every node is taken for a bone.
pub(crate) fn motion(bytes: &[u8]) -> Result<Motion, Fail> {
    let scene = open(bytes)?;
    let skeleton = Skeleton::load(&scene)?;
    let mut places = binds(skeleton.nodes.len(), &skeleton.skins);
    // Some files without a mesh still say where the bones were bound. With one,
    // the skin says it, as it does in the model that is made of this file.
    let meshless = skeleton.skins.is_empty();
    let poses = scene.poses.iter();
    let poses = poses.filter(|pose| meshless && pose.is_bind_pose);
    for bone in poses.flat_map(|pose| &pose.bone_poses) {
        if let Some(&node) = skeleton.node_of.get(&bone.bone_node.element.typed_id)
            && places[node].is_none()
        {
            places[node] = Some(matrix(&bone.bone_to_world, "a bind pose")?);
        }
    }
    Ok(Motion {
        clips: clips(&scene, &skeleton.node_of)?,
        nodes: skeleton.nodes,
        binds: places,
        bones: None,
    })
}

/// Meters and `+Y` up, turning the file no more than that takes. What a file says
/// to be its front cannot be trusted: the same character, exported for two
/// engines, says two things and faces the same way.
fn axes(file: &ufbx::CoordinateAxes) -> ufbx::CoordinateAxes {
    use ufbx::CoordinateAxis as Axis;
    let front = match file.right {
        Axis::PositiveX => Axis::PositiveZ,
        Axis::NegativeX => Axis::NegativeZ,
        Axis::PositiveZ => Axis::NegativeX,
        Axis::NegativeZ => Axis::PositiveX,
        Axis::PositiveY | Axis::NegativeY | Axis::Unknown => {
            return ufbx::CoordinateAxes::right_handed_y_up();
        }
    };
    ufbx::CoordinateAxes {
        right: file.right,
        up: Axis::PositiveY,
        front,
    }
}

fn open(bytes: &[u8]) -> Result<ufbx::SceneRoot, Fail> {
    let read = |options| ufbx::load_memory(bytes, options).map_err(|error| fail(&error));
    // Only to learn how it is turned.
    let head = read(ufbx::LoadOpts {
        ignore_geometry: true,
        ignore_animation: true,
        ignore_embedded: true,
        ..options()
    })?;
    read(ufbx::LoadOpts {
        target_axes: axes(&head.settings.axes),
        ..options()
    })
}

fn options() -> ufbx::LoadOpts<'static> {
    let limits = || ufbx::AllocatorOpts {
        memory_limit: MAX_MEMORY,
        ..Default::default()
    };
    ufbx::LoadOpts {
        temp_allocator: limits(),
        result_allocator: limits(),
        // It opens no other file by itself.
        load_external_files: false,
        file_format: ufbx::FileFormat::Fbx,
        no_format_from_extension: true,
        node_depth_limit: MAX_DEPTH as u32,
        generate_missing_normals: true,
        clean_skin_weights: true,
        use_blender_pbr_material: true,
        index_error_handling: ufbx::IndexErrorHandling::AbortLoading,
        target_unit_meters: 1.0,
        // Meters in the bones and in the meshes, instead of a scale at the root.
        space_conversion: ufbx::SpaceConversion::ModifyGeometry,
        handedness_conversion_axis: ufbx::MirrorAxis::X,
        geometry_transform_handling: ufbx::GeometryTransformHandling::ModifyGeometry,
        inherit_mode_handling: ufbx::InheritModeHandling::Compensate,
        ..Default::default()
    }
}

fn fail(error: &ufbx::Error) -> Fail {
    use ufbx::ErrorType as Type;
    // The rest of the error is text of the file, which may not be valid.
    let reason = error.description.to_string();
    match error.type_ {
        Type::MemoryLimit | Type::AllocationLimit | Type::OutOfMemory | Type::NodeDepthLimit => {
            unsupported(format!("the FBX is too large ({reason}); split it"))
        }
        Type::UnsupportedVersion => unsupported(format!("{reason}; export as FBX 7.4 or newer")),
        _ => malformed(format!("bad FBX: {reason}")),
    }
}

fn vec3(v: ufbx::Vec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn quat(q: ufbx::Quat) -> Quat {
    crate::scene::rotation(Vec4::new(q.x as f32, q.y as f32, q.z as f32, q.w as f32))
}

fn matrix(m: &ufbx::Matrix, what: &str) -> Result<Mat4, Fail> {
    let columns = [
        [m.m00, m.m10, m.m20, 0.0],
        [m.m01, m.m11, m.m21, 0.0],
        [m.m02, m.m12, m.m22, 0.0],
        [m.m03, m.m13, m.m23, 1.0],
    ];
    let matrix = Mat4::from_cols_array_2d(&columns.map(|c| c.map(|value| value as f32)));
    if matrix.is_finite() {
        Ok(matrix)
    } else {
        Err(malformed(format!(
            "{what} has an infinite or invalid transform"
        )))
    }
}

fn short_name(name: &str) -> String {
    name.chars().take(MAX_NAME).collect()
}

/// How the vertices of a mesh take the joints of its skin.
struct Bend {
    skin: usize,
    /// The joint of the node of the mesh, which holds the vertices that no bone
    /// moves. Only there if one is needed.
    still: Option<u16>,
}

#[derive(Default)]
struct Skeleton {
    nodes: Vec<Node>,
    skins: Vec<Skin>,
    /// From `typed_id` to the index in `nodes`.
    node_of: HashMap<u32, usize>,
    /// By the `typed_id` of the node that has the mesh.
    bends: HashMap<u32, Bend>,
}

impl Skeleton {
    fn load(scene: &ufbx::Scene) -> Result<Self, Fail> {
        let mut needed: HashSet<u32> = HashSet::new();
        let mut need = |node: &ufbx::Node| {
            let mut next = Some(node);
            while let Some(node) = next
                && !node.is_root
                && needed.insert(node.element.typed_id)
            {
                next = node.parent.as_deref();
            }
        };
        let mut total = 0;
        let mut bent = Vec::new();
        for node in &scene.nodes {
            let Some(mesh) = &node.mesh else { continue };
            if mesh.skin_deformers.count > 1 {
                tracing::warn!("a mesh has more than one skin: only the first one bends it");
            }
            let Some(skin) = mesh.skin_deformers.iter().next() else {
                continue;
            };
            let bones = skin.clusters.iter().map(|cluster| &cluster.bone_node);
            if bones.clone().any(|bone| bone.is_none()) {
                return Err(malformed("a skin refers to a bone that does not exist"));
            }
            if skin.clusters.count == 0 {
                tracing::warn!("a mesh has a skin without bones: it will not bend");
                continue;
            }
            for bone in bones.flatten() {
                need(bone);
            }
            let loose = skin.vertices.iter().any(|vertex| vertex.num_weights == 0)
                || skin.vertices.len() < mesh.num_vertices;
            if loose {
                need(node);
            }
            let joints = skin.clusters.count + usize::from(loose);
            total += joints;
            if joints > MAX_JOINTS || total > MAX_TOTAL_JOINTS {
                return Err(unsupported(format!(
                    "the model has too many joints (a skin has {joints}, and the limit is \
                     {MAX_JOINTS}); simplify the skeleton"
                )));
            }
            bent.push((node, skin, loose));
        }
        // Exporters leave the bones without vertices out of the skin. A file
        // without any mesh is all skeleton.
        let whole = scene.nodes.iter().all(|node| node.mesh.is_none());
        if whole || !bent.is_empty() {
            let bones = scene.nodes.iter().filter(|n| whole || n.bone.is_some());
            bones.for_each(|node| need(node));
        }
        if needed.len() > MAX_NODES {
            return Err(unsupported("the model has too many nodes; simplify it"));
        }

        let mut skeleton = Self::default();
        // By depth, so parents come first.
        for node in scene.nodes.iter() {
            if !needed.contains(&node.element.typed_id) {
                continue;
            }
            let parent = node.parent.as_ref().filter(|parent| !parent.is_root);
            let parent = parent
                .map(|parent| skeleton.node_of.get(&parent.element.typed_id).copied())
                .map(|found| found.ok_or_else(|| malformed("a bone comes before its parent")))
                .transpose()?;
            let place = &node.local_transform;
            let rest = Placement {
                translation: vec3(place.translation),
                rotation: quat(place.rotation),
                scale: vec3(place.scale),
            };
            if !rest.matrix().is_finite() {
                return Err(malformed("a bone has an infinite or invalid transform"));
            }
            let index = skeleton.nodes.len();
            skeleton.node_of.insert(node.element.typed_id, index);
            skeleton.nodes.push(Node {
                name: short_name(&node.element.name),
                parent,
                rest,
            });
        }
        if !worlds(&skeleton.nodes).iter().all(Mat4::is_finite) {
            return Err(malformed("the transforms of the bones overflow"));
        }

        for (node, source, loose) in bent {
            let mut skin = Skin {
                joints: Vec::with_capacity(source.clusters.count + 1),
                inverse_binds: Vec::with_capacity(source.clusters.count + 1),
            };
            // The mesh is kept as it is in the world at rest, as other tools expect
            // of a skin, so that a bind is where the bone was in it.
            let back = matrix(&node.geometry_to_world, "a mesh")?.inverse();
            if !back.is_finite() {
                return Err(malformed("a mesh with a skin has a null scale"));
            }
            let mut add = |node: &ufbx::Node, bind: &ufbx::Matrix| {
                let joint = skeleton.node_of.get(&node.element.typed_id);
                skin.joints
                    .push(*joint.ok_or_else(|| malformed("a bone is not in the scene"))?);
                skin.inverse_binds.push(matrix(bind, "a bone")? * back);
                Ok(())
            };
            for cluster in &source.clusters {
                if let Some(bone) = &cluster.bone_node {
                    add(bone, &cluster.geometry_to_bone)?;
                }
            }
            if loose {
                add(node, &node.geometry_to_node)?;
            }
            let bend = Bend {
                skin: skeleton.skins.len(),
                still: loose.then_some(source.clusters.count as u16),
            };
            skeleton.bends.insert(node.element.typed_id, bend);
            skeleton.skins.push(skin);
        }
        Ok(skeleton)
    }
}

/// A primitive already in the model.
#[derive(Clone, Copy)]
struct Part {
    index: usize,
    bounds: Option<Bounds>,
}

struct Builder<'a> {
    base: Option<&'a Path>,
    /// Of the nodes at rest.
    worlds: Vec<Mat4>,
    model: &'a mut Model,
    materials: Materials,
    /// These two by `typed_id`.
    material_of: HashMap<u32, usize>,
    texture_of: HashMap<u32, Option<usize>>,
    default: Option<usize>,
    /// By mesh, material part and node, when the skin is its own.
    parts: HashMap<(u32, u32, Option<u32>), Option<Part>>,
    /// How many more of these the model may have.
    vertices: usize,
    indices: usize,
}

impl Builder<'_> {
    fn place(&mut self, node: &ufbx::Node, bends: &HashMap<u32, Bend>) -> Result<(), Fail> {
        let Some(mesh) = &node.mesh else {
            return Ok(());
        };
        let bend = bends.get(&node.element.typed_id);
        let world = matrix(&node.geometry_to_world, "a mesh")?;
        let name = Some(&node.element.name)
            .filter(|name| !name.is_empty())
            .map(|name| short_name(name));
        for part in &mesh.material_parts {
            if part.num_triangles == 0 {
                continue;
            }
            if self.model.instances.len() == MAX_INSTANCES {
                return Err(unsupported("the scene has too many mesh instances"));
            }
            let own = bend.map(|_| node.element.typed_id);
            let key = (mesh.element.typed_id, part.index, own);
            let built = match self.parts.get(&key) {
                Some(&built) => built,
                None => {
                    let skinned = bend.map(|bend| (bend, world));
                    let built = self.build(mesh, part, skinned)?;
                    self.parts.insert(key, built);
                    built
                }
            };
            let Some(built) = built else { continue };
            // A skin already places the mesh: its node does not count.
            let (transform, bones) = match bend {
                Some(bend) => {
                    let skin = &self.model.skins[bend.skin];
                    let bones = 0..skin.joints.len();
                    let bones = bones.map(|joint| skin.joint(joint, &self.worlds));
                    (Mat4::IDENTITY, bones.collect())
                }
                None => (world, vec![world]),
            };
            let overflows = |matrix: &Mat4| {
                let mut corners = built.bounds.into_iter().flat_map(corners);
                corners.any(|corner| !matrix.transform_point3(corner).is_finite())
            };
            if bones.iter().any(overflows) {
                return Err(malformed("a transformed position overflows"));
            }
            let material = match node.materials.get(part.index as usize) {
                Some(material) => self.material(material)?,
                None => self.default_material(),
            };
            self.model.instances.push(Instance {
                name: name.clone(),
                primitive: built.index,
                material,
                transform,
                skin: bend.map(|bend| bend.skin),
            });
        }
        Ok(())
    }

    /// `None` if no triangle is left.
    fn build(
        &mut self,
        mesh: &ufbx::Mesh,
        part: &ufbx::MeshPart,
        // With where the mesh is.
        bend: Option<(&Bend, Mat4)>,
    ) -> Result<Option<Part>, Fail> {
        // Normals go by the inverse transpose, which takes care of uneven scales.
        let placed = bend.map(|(_, world)| (world, world.inverse().transpose()));
        let too_many =
            || unsupported("the model has too many vertices or indices; simplify or split it");
        self.indices = part
            .num_triangles
            .checked_mul(3)
            .and_then(|count| self.indices.checked_sub(count))
            .ok_or_else(too_many)?;
        let mut primitive = Primitive {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            influences: Vec::new(),
            indices: Vec::with_capacity(part.num_triangles * 3),
        };
        // The same point with another normal or UV is another vertex.
        let mut seen: HashMap<(u32, [u32; 3], [u32; 2]), u32> = HashMap::new();
        let mut triangles = Vec::new();
        for &face in &part.face_indices {
            let (Some(&source), hole) = (
                mesh.faces.get(face as usize),
                mesh.face_hole.get(face as usize).copied(),
            ) else {
                return Err(malformed("a mesh refers to a face that does not exist"));
            };
            if hole.unwrap_or(false) {
                continue;
            }
            let count = ufbx::triangulate_face_vec(&mut triangles, mesh, source);
            for &corner in triangles.iter().take(count as usize * 3) {
                let corner = corner as usize;
                let vertex = mesh.vertex_indices[corner];
                let position = vec3(mesh.vertex_position[corner]);
                if !position.is_finite() {
                    return Err(malformed("a vertex position is infinite or not a number"));
                }
                let normal = if mesh.vertex_normal.exists {
                    vec3(mesh.vertex_normal[corner])
                } else {
                    Vec3::ZERO
                };
                let uv = if mesh.vertex_uv.exists {
                    let uv = mesh.vertex_uv[corner];
                    // FBX measures it from the bottom of the image.
                    let uv = Vec2::new(uv.x as f32, 1.0 - uv.y as f32);
                    if uv.is_finite() { uv } else { Vec2::ZERO }
                } else {
                    Vec2::ZERO
                };
                let (position, normal) = match &placed {
                    Some((world, turn)) => (
                        world.transform_point3(position),
                        turn.transform_vector3(normal),
                    ),
                    None => (position, normal),
                };
                if !position.is_finite() {
                    return Err(malformed("a transformed position overflows"));
                }
                let key = (
                    vertex,
                    normal.to_array().map(f32::to_bits),
                    uv.to_array().map(f32::to_bits),
                );
                let next = primitive.positions.len() as u32;
                let index = *seen.entry(key).or_insert(next);
                if index == next {
                    self.vertices = self.vertices.checked_sub(1).ok_or_else(too_many)?;
                    primitive.positions.push(position);
                    primitive.normals.push(unit(normal.as_dvec3()));
                    primitive.uvs.push(uv);
                    if let Some((bend, _)) = bend {
                        primitive.influences.push(influence(mesh, vertex, bend)?);
                    }
                }
                primitive.indices.push(index);
            }
        }
        if primitive.indices.is_empty() {
            return Ok(None);
        }
        // Mirrored vertices turn their triangles inside out.
        if placed.is_some_and(|(world, _)| world.determinant() < 0.0) {
            for triangle in primitive.indices.as_chunks_mut::<3>().0 {
                triangle.swap(1, 2);
            }
        }
        if let Some((bend, _)) = bend
            && joint_count(&primitive.influences) > self.model.skins[bend.skin].joints.len()
        {
            return Err(malformed(
                "a vertex uses a joint that its skin does not have",
            ));
        }
        let part = Part {
            index: self.model.primitives.len(),
            bounds: bounds(primitive.positions.iter().copied()),
        };
        self.model.primitives.push(primitive);
        Ok(Some(part))
    }

    fn default_material(&mut self) -> usize {
        let materials = &mut self.model.materials;
        *self.default.get_or_insert_with(|| {
            materials.push(plain_material());
            materials.len() - 1
        })
    }

    fn material(&mut self, source: &ufbx::Material) -> Result<usize, Fail> {
        let id = source.element.typed_id;
        if let Some(&found) = self.material_of.get(&id) {
            return Ok(found);
        }
        let pbr = &source.pbr;
        let number = |map: &ufbx::MaterialMap, missing: f32| {
            let value = map.value_vec4.x as f32;
            if map.has_value && value.is_finite() {
                value
            } else {
                missing
            }
        };
        let color = |map: &ufbx::MaterialMap, factor: &ufbx::MaterialMap, missing: Vec3| {
            let value = &map.value_vec4;
            let value = Vec3::new(value.x as f32, value.y as f32, value.z as f32);
            let value = if map.has_value { value } else { missing };
            let value = value * number(factor, 1.0);
            if value.is_finite() { value } else { missing }
        };
        let base = color(&pbr.base_color, &pbr.base_factor, Vec3::ONE);
        let base_color_texture = self.texture(&pbr.base_color)?;
        let normal_texture = match self.texture(&pbr.normal_map)? {
            Some(map) => Some(map),
            // Where the FBX of Blender and of Mixamo have it.
            None => self.texture(&source.fbx.normal_map)?,
        };
        let emissive_texture = self.texture(&pbr.emission_color)?;
        if [&pbr.roughness, &pbr.metalness, &pbr.glossiness]
            .iter()
            .any(|map| map.texture.is_some())
        {
            tracing::warn!(
                "material `{}`: its maps of roughness and metalness are ignored. Export as glTF \
                 to have them",
                short_name(&source.element.name)
            );
        }
        // The hair and the lashes of many characters are cut out of a plane.
        let cut = base_color_texture.is_some() && pbr.opacity.texture.is_some();
        let emissive = color(&pbr.emission_color, &pbr.emission_factor, Vec3::ZERO);
        let material = Material {
            name: Some(short_name(&source.element.name)),
            base_color: base.clamp(Vec3::ZERO, Vec3::ONE).extend(1.0),
            base_color_texture,
            metallic: if source.features.metalness.enabled {
                number(&pbr.metalness, 0.0).clamp(0.0, 1.0)
            } else {
                0.0
            },
            roughness: number(&pbr.roughness, 0.8).clamp(0.0, 1.0),
            normal_texture,
            emissive: emissive.clamp(Vec3::ZERO, Vec3::ONE),
            emissive_texture,
            alpha_cutoff: cut.then_some(0.5),
            double_sided: source.features.double_sided.enabled,
            ..plain_material()
        };
        self.model.materials.push(material);
        self.material_of.insert(id, self.model.materials.len() - 1);
        Ok(self.model.materials.len() - 1)
    }

    fn texture(&mut self, map: &ufbx::MaterialMap) -> Result<Option<usize>, Fail> {
        let Some(source) = map.texture.as_deref().filter(|_| map.texture_enabled) else {
            return Ok(None);
        };
        // A layered one shows the file at the bottom.
        let source = match source.type_ {
            ufbx::TextureType::File => source,
            _ => match source.file_textures.iter().next() {
                Some(file) => file,
                None => return Ok(None),
            },
        };
        let id = source.element.typed_id;
        if let Some(&found) = self.texture_of.get(&id) {
            return Ok(found);
        }
        let found = self.image(source)?.map(|image| {
            let wrap = |mode| match mode {
                ufbx::WrapMode::Repeat => Wrap::Repeat,
                ufbx::WrapMode::Clamp => Wrap::Clamp,
            };
            self.model.textures.push(Texture {
                image,
                wrap_u: wrap(source.wrap_u),
                wrap_v: wrap(source.wrap_v),
                filter: Filter::Linear,
            });
            self.model.textures.len() - 1
        });
        self.texture_of.insert(id, found);
        Ok(found)
    }

    fn image(&mut self, source: &ufbx::Texture) -> Result<Option<usize>, Fail> {
        let index = source.element.typed_id as usize;
        let decoded = if !source.content.is_empty() {
            self.materials.decode(&source.content, index)
        } else {
            let file = self.base.and_then(|base| external_image(base, source));
            let Some(file) = file else {
                tracing::warn!(
                    "the image `{}` is neither in the FBX nor beside it, and is left out. Copy it \
                     to the folder of the model",
                    short_name(file_name(source))
                );
                return Ok(None);
            };
            let bytes = read_file(&file, MAX_BYTES).map_err(|cause| Fail::read(&file, cause))?;
            self.materials.decode(&bytes, index)
        };
        let decoded = match decoded {
            Ok(decoded) => decoded,
            // FBX often comes with a TGA or a PSD, and the rest is still good.
            Err(Fail::Image(reason)) => {
                tracing::warn!(
                    "`{}` is left out: {reason}. Convert it to PNG and export again",
                    short_name(file_name(source))
                );
                return Ok(None);
            }
            Err(fail) => return Err(fail),
        };
        self.model.images.push(decoded);
        Ok(Some(self.model.images.len() - 1))
    }
}

/// Matte and white.
fn plain_material() -> Material {
    Material {
        metallic: 0.0,
        roughness: 0.8,
        ..crate::material::default_material()
    }
}

fn file_name(texture: &ufbx::Texture) -> &str {
    let path = if texture.relative_filename.is_empty() {
        &texture.filename
    } else {
        &texture.relative_filename
    };
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// Where the image of a texture is. FBX has the path of whoever exported it, so
/// it is looked for below the folder of the model and then right beside it. It
/// never leads out of that folder.
fn external_image(base: &Path, texture: &ufbx::Texture) -> Option<PathBuf> {
    let safe = |part: &&str| !part.is_empty() && *part != ".." && !part.contains([':', '\0']);
    let written: Vec<&str> = texture.relative_filename.split(['/', '\\']).collect();
    let below = written.iter().all(safe).then(|| written.join("/"));
    let beside = Some(file_name(texture)).filter(safe).map(str::to_owned);
    below
        .into_iter()
        .chain(beside)
        .map(|path| base.join(path))
        .find(|path| std::fs::symlink_metadata(path).is_ok_and(|found| !found.is_dir()))
}

/// The four joints that move a vertex the most.
fn influence(mesh: &ufbx::Mesh, vertex: u32, bend: &Bend) -> Result<Influence, Fail> {
    let skin = mesh.skin_deformers.iter().next();
    let weights = skin.and_then(|skin| {
        let vertex = skin.vertices.get(vertex as usize)?;
        let start = vertex.weight_begin as usize;
        skin.weights
            .get(start..start.checked_add(vertex.num_weights as usize)?)
    });
    // From the largest to the smallest.
    let weights = weights.unwrap_or_default().iter().take(4);
    let mut influence = Influence {
        joints: [0; 4],
        weights: [0.0; 4],
    };
    let sum: f64 = weights.clone().map(|weight| weight.weight).sum();
    if sum > 0.0 && sum.is_finite() {
        for (slot, weight) in weights.enumerate() {
            let share = (weight.weight / sum) as f32;
            if share > 0.0 {
                influence.joints[slot] = u16::try_from(weight.cluster_index)
                    .map_err(|_| malformed("a vertex uses a joint that does not exist"))?;
                influence.weights[slot] = share;
            }
        }
        return Ok(influence);
    }
    influence.joints[0] = bend
        .still
        .ok_or_else(|| malformed("the weights of a vertex are not valid"))?;
    influence.weights[0] = 1.0;
    Ok(influence)
}

fn clips(scene: &ufbx::Scene, node_of: &HashMap<u32, usize>) -> Result<Vec<Clip>, Fail> {
    if scene.anim_stacks.count > MAX_CLIPS {
        return Err(unsupported(format!(
            "the model has more than {MAX_CLIPS} animations; split it"
        )));
    }
    let mut clips = Vec::new();
    let mut left = MAX_KEYS;
    let mut names = HashSet::new();
    for stack in &scene.anim_stacks {
        let written = short_name(&stack.element.name);
        // Blender writes `Armature|Walk`.
        let name = match written.rsplit_once('|') {
            Some((_, name)) if !name.is_empty() && !names.contains(name) => name.to_owned(),
            _ => written,
        };
        let limits = || ufbx::AllocatorOpts {
            memory_limit: MAX_MEMORY,
            ..Default::default()
        };
        let options = ufbx::BakeOpts {
            temp_allocator: limits(),
            result_allocator: limits(),
            trim_start_time: true,
            resample_rate: SAMPLES,
            ..Default::default()
        };
        let baked = ufbx::bake_anim(scene, &stack.anim, options).map_err(|error| fail(&error))?;
        let mut channels = Vec::new();
        for node in &baked.nodes {
            let Some(&index) = node_of.get(&node.typed_id) else {
                continue;
            };
            let places = &node.translation_keys;
            let places = places.iter().map(|key| (key.time, vec3(key.value)));
            let turns = &node.rotation_keys;
            let turns = turns.iter().map(|key| (key.time, quat(key.value)));
            let scales = &node.scale_keys;
            let scales = scales.iter().map(|key| (key.time, vec3(key.value)));
            let three = [
                keys(places, Vec3::is_finite, &mut left)?
                    .map(|(times, keys)| (times, Values::Translation(keys))),
                keys(turns, Quat::is_finite, &mut left)?
                    .map(|(times, keys)| (times, Values::Rotation(keys))),
                keys(scales, Vec3::is_finite, &mut left)?
                    .map(|(times, keys)| (times, Values::Scale(keys))),
            ];
            channels.extend(three.into_iter().flatten().map(|(times, values)| Channel {
                node: index,
                times,
                values,
                steps: false,
            }));
        }
        if channels.is_empty() {
            tracing::warn!("animation `{name}` moves no joint and is ignored");
            continue;
        }
        channels.sort_by_key(|channel| channel.node);
        names.insert(name.clone());
        clips.push(Clip::new(name, channels));
    }
    Ok(clips)
}

type Keys<T> = (Vec<f32>, Vec<T>);

/// `None` without keys. A step comes as two keys a millisecond apart.
fn keys<T: Copy>(
    source: impl ExactSizeIterator<Item = (f64, T)>,
    valid: fn(T) -> bool,
    left: &mut usize,
) -> Result<Option<Keys<T>>, Fail> {
    *left = left
        .checked_sub(source.len())
        .ok_or_else(|| unsupported("the animations have too many keys; split the file"))?;
    let (mut times, mut values) = (Vec::new(), Vec::new());
    for (time, value) in source {
        let time = time as f32;
        if !time.is_finite() || !valid(value) {
            return Err(malformed("an animation has an infinite or invalid key"));
        }
        let time = time.max(0.0);
        // Too close for 32 bits, the last one wins.
        if times.last().is_some_and(|&last| time <= last) {
            times.pop();
            values.pop();
        }
        if times.last().is_some_and(|&last| time <= last) {
            return Err(malformed("the key times of an animation do not increase"));
        }
        times.push(time);
        values.push(value);
    }
    Ok((!times.is_empty()).then_some((times, values)))
}
