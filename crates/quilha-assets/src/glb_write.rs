//! Writes the GLB files that `quilha import` makes: a character with its
//! skeleton, or clips with the skeleton they were made for. Both are plain
//! glTF 2.0 that other programs open.

use std::collections::HashMap;
use std::io::Cursor;

use glam::Vec3;
use serde_json::{Value, json};

use crate::error::{Fail, unsupported};
use crate::reduce::round;
use crate::{
    AssetError, Clip, ClipSet, Filter, Material, Model, Node, Placement, Texture, Values, Wrap,
};

/// Of what this version writes in the `extras` of its files.
pub(crate) const FILE_VERSION: u32 = 1;

const FLOAT: u32 = 5126;
const U16: u32 = 5123;
const U32: u32 = 5125;
const I16: u32 = 5122;

/// `model` as a GLB, with its images as PNG and without its clips, which go to
/// files of their own (see [`write_clips`]).
pub fn write_model(model: &Model) -> Result<Vec<u8>, AssetError> {
    let write = || {
        let mut file = File::new(&model.nodes);
        // Bones that move no vertex are in no skin, and clips may move them.
        file.root["asset"]["extras"] = json!({
            "quilha": { "version": FILE_VERSION, "skeleton": model.nodes.len() }
        });
        file.model(model)?;
        file.finish()
    };
    write().map_err(|fail: Fail| fail.in_file("<GLB to write>".into()))
}

/// `set` as a `.clip`: a GLB with the skeleton, its known bones and the clips,
/// but no mesh. Reduce the clips before (see [`reduce`](crate::reduce)).
pub fn write_clips(set: &ClipSet) -> Result<Vec<u8>, AssetError> {
    let mut file = File::new(&set.nodes);
    let bones = set.bones.iter();
    let bones = bones.map(|(bone, node)| (bone.name().to_owned(), json!(node)));
    let bones: serde_json::Map<String, Value> = bones.collect();
    file.root["asset"]["extras"] = json!({
        "quilha": { "version": FILE_VERSION, "bones": bones }
    });
    let clips: Vec<Value> = set.clips.iter().map(|clip| file.clip(clip)).collect();
    if !clips.is_empty() {
        file.root["animations"] = clips.into();
    }
    let bytes = file.finish();
    bytes.map_err(|fail| fail.in_file("<clips to write>".into()))
}

struct File {
    root: Value,
    nodes: Vec<Value>,
    /// Of the top of the scene.
    tops: Vec<usize>,
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    /// Tracks of the same clip mostly have the same times.
    times: HashMap<Vec<u32>, usize>,
}

impl File {
    fn new(skeleton: &[Node]) -> Self {
        let mut children = vec![Vec::new(); skeleton.len()];
        let mut tops = Vec::new();
        for (index, node) in skeleton.iter().enumerate() {
            match node.parent {
                Some(parent) => children[parent].push(index),
                None => tops.push(index),
            }
        }
        let nodes = skeleton.iter().zip(children).map(|(node, children)| {
            let Placement {
                translation,
                rotation,
                scale,
            } = node.rest;
            let mut value = json!({
                "name": node.name,
                "translation": translation.to_array(),
                "rotation": rotation.to_array(),
            });
            if scale != Vec3::ONE {
                value["scale"] = json!(scale.to_array());
            }
            if !children.is_empty() {
                value["children"] = json!(children);
            }
            value
        });
        Self {
            root: json!({ "asset": { "version": "2.0", "generator": "Quilha" } }),
            nodes: nodes.collect(),
            tops,
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
            times: HashMap::new(),
        }
    }

    fn view(&mut self, bytes: impl IntoIterator<Item = u8>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let start = self.bin.len();
        self.bin.extend(bytes);
        let length = self.bin.len() - start;
        self.views
            .push(json!({ "buffer": 0, "byteOffset": start, "byteLength": length }));
        self.views.len() - 1
    }

    fn accessor(
        &mut self,
        bytes: impl IntoIterator<Item = u8>,
        component: u32,
        kind: &str,
        count: usize,
    ) -> usize {
        let view = self.view(bytes);
        self.accessors.push(json!({
            "bufferView": view, "componentType": component, "type": kind, "count": count,
        }));
        self.accessors.len() - 1
    }

    fn floats(&mut self, values: impl IntoIterator<Item = f32>, kind: &str, count: usize) -> usize {
        let bytes = values.into_iter().flat_map(f32::to_le_bytes);
        self.accessor(bytes, FLOAT, kind, count)
    }

    fn vectors(&mut self, values: &[Vec3]) -> usize {
        let parts = values.iter().flat_map(Vec3::to_array);
        self.floats(parts, "VEC3", values.len())
    }

    fn clip(&mut self, clip: &Clip) -> Value {
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for channel in &clip.channels {
            let key: Vec<u32> = channel.times.iter().map(|time| time.to_bits()).collect();
            let input = match self.times.get(&key) {
                Some(&input) => input,
                None => {
                    let times = &channel.times;
                    let input = self.floats(times.iter().copied(), "SCALAR", times.len());
                    self.accessors[input]["min"] = json!([times.first()]);
                    self.accessors[input]["max"] = json!([times.last()]);
                    self.times.insert(key, input);
                    input
                }
            };
            let (path, output) = match &channel.values {
                Values::Translation(keys) => ("translation", self.vectors(keys)),
                Values::Scale(keys) => ("scale", self.vectors(keys)),
                Values::Rotation(keys) => {
                    let parts = keys.iter().flat_map(|&turn| round(turn));
                    let bytes = parts.flat_map(i16::to_le_bytes);
                    let output = self.accessor(bytes, I16, "VEC4", keys.len());
                    self.accessors[output]["normalized"] = true.into();
                    ("rotation", output)
                }
            };
            let interpolation = if channel.steps { "STEP" } else { "LINEAR" };
            channels.push(json!({
                "sampler": samplers.len(),
                "target": { "node": channel.node, "path": path },
            }));
            samplers.push(json!({
                "input": input, "output": output, "interpolation": interpolation,
            }));
        }
        json!({ "name": clip.name, "channels": channels, "samplers": samplers })
    }

    fn model(&mut self, model: &Model) -> Result<(), Fail> {
        // The arrays of a mesh are written once, however many times it is placed.
        let primitives: Vec<Value> = model
            .primitives
            .iter()
            .map(|primitive| {
                let count = primitive.positions.len();
                let position = self.vectors(&primitive.positions);
                if let Some((lo, hi)) = crate::bounds(primitive.positions.iter().copied()) {
                    self.accessors[position]["min"] = json!(lo.to_array());
                    self.accessors[position]["max"] = json!(hi.to_array());
                }
                let normal = self.vectors(&primitive.normals);
                let uvs = primitive.uvs.iter().flat_map(|uv| uv.to_array());
                let uv = self.floats(uvs, "VEC2", count);
                let mut attributes =
                    json!({ "POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv });
                let influences = &primitive.influences;
                if !influences.is_empty() {
                    let joints = influences.iter().flat_map(|influence| influence.joints);
                    let joints = joints.flat_map(u16::to_le_bytes);
                    attributes["JOINTS_0"] = self.accessor(joints, U16, "VEC4", count).into();
                    let weights = influences.iter().flat_map(|influence| influence.weights);
                    attributes["WEIGHTS_0"] = self.floats(weights, "VEC4", count).into();
                }
                let indices = primitive
                    .indices
                    .iter()
                    .flat_map(|index| index.to_le_bytes());
                let indices = self.accessor(indices, U32, "SCALAR", primitive.indices.len());
                json!({ "attributes": attributes, "indices": indices })
            })
            .collect();

        let mut meshes = Vec::new();
        for instance in &model.instances {
            let mut primitive = primitives[instance.primitive].clone();
            primitive["material"] = instance.material.into();
            let mut node = json!({ "mesh": meshes.len() });
            if let Some(name) = &instance.name {
                node["name"] = json!(name);
            }
            match instance.skin {
                Some(skin) => node["skin"] = skin.into(),
                None => node["matrix"] = json!(instance.transform.to_cols_array()),
            }
            meshes.push(json!({ "primitives": [primitive] }));
            self.tops.push(self.nodes.len());
            self.nodes.push(node);
        }
        let mut skins = Vec::new();
        for skin in &model.skins {
            let binds = skin.inverse_binds.iter().flat_map(|bind| {
                // A row that is not exactly this one is not valid.
                let mut bind = *bind;
                bind.x_axis.w = 0.0;
                bind.y_axis.w = 0.0;
                bind.z_axis.w = 0.0;
                bind.w_axis.w = 1.0;
                bind.to_cols_array()
            });
            let binds = self.floats(binds, "MAT4", skin.inverse_binds.len());
            skins.push(json!({ "joints": skin.joints, "inverseBindMatrices": binds }));
        }

        let mut images = Vec::new();
        for image in &model.images {
            let mut png = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut png), ::image::ImageFormat::Png)
                .map_err(|error| Fail::Image(error.to_string()))?;
            let view = self.view(png);
            images.push(json!({ "bufferView": view, "mimeType": "image/png" }));
        }
        let samplers: Vec<Value> = model.textures.iter().map(sampler).collect();
        let textures = model.textures.iter().enumerate();
        let textures: Vec<Value> = textures
            .map(|(index, texture)| json!({ "source": texture.image, "sampler": index }))
            .collect();
        let materials: Vec<Value> = model.materials.iter().map(material).collect();
        for (name, list) in [
            ("meshes", meshes),
            ("skins", skins),
            ("images", images),
            ("samplers", samplers),
            ("textures", textures),
            ("materials", materials),
        ] {
            // An empty list is not valid.
            if !list.is_empty() {
                self.root[name] = list.into();
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<u8>, Fail> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        if !self.bin.is_empty() {
            self.root["buffers"] = json!([{ "byteLength": self.bin.len() }]);
            self.root["bufferViews"] = self.views.into();
            self.root["accessors"] = self.accessors.into();
        }
        let mut scene = json!({});
        if !self.nodes.is_empty() {
            scene["nodes"] = json!(self.tops);
            self.root["nodes"] = self.nodes.into();
        }
        self.root["scenes"] = json!([scene]);
        self.root["scene"] = json!(0);
        let mut text = self.root.to_string().into_bytes();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let total = 12 + 8 + text.len() + 8 + self.bin.len();
        let size = |length: usize| {
            u32::try_from(length)
                .map(u32::to_le_bytes)
                .map_err(|_| unsupported("the file would have more than 4 GiB; split it"))
        };
        let mut file = Vec::with_capacity(total);
        file.extend(b"glTF");
        file.extend(2u32.to_le_bytes());
        file.extend([0; 4]);
        for (kind, bytes) in [(b"JSON", &text), (b"BIN\0", &self.bin)] {
            if !bytes.is_empty() {
                file.extend(size(bytes.len())?);
                file.extend(kind);
                file.extend(bytes);
            }
        }
        let total = size(file.len())?;
        file[8..12].copy_from_slice(&total);
        Ok(file)
    }
}

fn sampler(texture: &Texture) -> Value {
    let wrap = |wrap| match wrap {
        Wrap::Repeat => 10497,
        Wrap::Mirror => 33648,
        Wrap::Clamp => 33071,
    };
    let (far, near) = match texture.filter {
        Filter::Linear => (9987, 9729),
        Filter::Nearest => (9984, 9728),
    };
    json!({
        "wrapS": wrap(texture.wrap_u), "wrapT": wrap(texture.wrap_v),
        "minFilter": far, "magFilter": near,
    })
}

fn material(material: &Material) -> Value {
    let texture = |index: usize| json!({ "index": index });
    let mut pbr = json!({
        "baseColorFactor": material.base_color.to_array(),
        "metallicFactor": material.metallic,
        "roughnessFactor": material.roughness,
    });
    if let Some(index) = material.base_color_texture {
        pbr["baseColorTexture"] = texture(index);
    }
    if let Some(index) = material.metallic_roughness_texture {
        pbr["metallicRoughnessTexture"] = texture(index);
    }
    let mut value = json!({
        "pbrMetallicRoughness": pbr,
        "emissiveFactor": material.emissive.to_array(),
        "doubleSided": material.double_sided,
    });
    if let Some(name) = &material.name {
        value["name"] = json!(name);
    }
    if let Some(index) = material.normal_texture {
        value["normalTexture"] = json!({ "index": index, "scale": material.normal_scale });
    }
    if let Some(index) = material.emissive_texture {
        value["emissiveTexture"] = texture(index);
    }
    if let Some(cutoff) = material.alpha_cutoff {
        value["alphaMode"] = json!("MASK");
        value["alphaCutoff"] = json!(cutoff);
    }
    value
}
