//! Small glTF and GLB files built in code.

#![allow(dead_code)]

use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};

pub const I8: u32 = 5120;
pub const U8: u32 = 5121;
pub const U16: u32 = 5123;
pub const U32: u32 = 5125;
pub const F32: u32 = 5126;

pub struct Builder {
    pub doc: Value,
    pub bin: Vec<u8>,
}

impl Builder {
    pub fn new() -> Self {
        Self {
            doc: json!({
                "asset": {"version": "2.0"},
                "buffers": [], "bufferViews": [], "accessors": [],
                "meshes": [], "nodes": [], "scenes": [{"nodes": []}], "scene": 0,
            }),
            bin: Vec::new(),
        }
    }

    pub fn push(&mut self, list: &str, value: Value) -> usize {
        if !self.doc[list].is_array() {
            self.doc[list] = json!([]);
        }
        let list = self.doc[list].as_array_mut().expect("array");
        list.push(value);
        list.len() - 1
    }

    pub fn view(&mut self, bytes: &[u8], stride: Option<usize>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut view = json!({
            "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len(),
        });
        if let Some(stride) = stride {
            view["byteStride"] = json!(stride);
        }
        self.bin.extend_from_slice(bytes);
        self.push("bufferViews", view)
    }

    pub fn accessor(&mut self, bytes: &[u8], component: u32, kind: &str, count: usize) -> usize {
        let view = self.view(bytes, None);
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": component, "type": kind, "count": count}),
        )
    }

    pub fn vec3(&mut self, data: &[[f32; 3]]) -> usize {
        self.accessor(&floats(data.as_flattened()), F32, "VEC3", data.len())
    }

    pub fn indices(&mut self, data: &[u32], component: u32) -> usize {
        let width = match component {
            U8 => 1,
            U16 => 2,
            _ => 4,
        };
        let bytes: Vec<u8> = data
            .iter()
            .flat_map(|i| i.to_le_bytes()[..width].to_vec())
            .collect();
        self.accessor(&bytes, component, "SCALAR", data.len())
    }

    /// A mesh with one primitive placed by one root node. Returns the node.
    pub fn place(&mut self, primitive: Value) -> usize {
        let mesh = self.push("meshes", json!({"primitives": [primitive]}));
        let node = self.push("nodes", json!({"mesh": mesh}));
        self.root(node);
        node
    }

    pub fn root(&mut self, node: usize) {
        self.doc["scenes"][0]["nodes"]
            .as_array_mut()
            .expect("array")
            .push(json!(node));
    }

    fn with_buffer(&self, uri: Option<String>) -> Value {
        let mut doc = self.doc.clone();
        if !self.bin.is_empty() {
            let mut buffer = json!({"byteLength": self.bin.len()});
            if let Some(uri) = uri {
                buffer["uri"] = json!(uri);
            }
            doc["buffers"] = json!([buffer]);
        }
        doc
    }

    pub fn glb(&self) -> Vec<u8> {
        glb(&self.with_buffer(None), &self.bin)
    }

    pub fn gltf(&self) -> Vec<u8> {
        let uri = data_uri("application/octet-stream", &self.bin);
        self.with_buffer(Some(uri)).to_string().into_bytes()
    }

    pub fn gltf_with_uri(&self, uri: &str) -> Vec<u8> {
        self.with_buffer(Some(uri.into())).to_string().into_bytes()
    }

    pub fn document(&self) -> Value {
        self.with_buffer(Some(data_uri("", &self.bin)))
    }
}

pub fn glb(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = doc.to_string().into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut bin = bin.to_vec();
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    let total = 12 + 8 + json.len() + 8 + bin.len();
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    out.extend((json.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

pub fn floats(data: &[f32]) -> Vec<u8> {
    data.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn data_uri(media: &str, bytes: &[u8]) -> String {
    format!("data:{media};base64,{}", STANDARD.encode(bytes))
}

pub fn picture(format: ImageFormat) -> Vec<u8> {
    let image = RgbaImage::from_fn(2, 3, |x, y| Rgba([x as u8 * 200, y as u8 * 90, 7, 255]));
    let mut out = Cursor::new(Vec::new());
    if format == ImageFormat::Jpeg {
        image::DynamicImage::ImageRgba8(image)
            .into_rgb8()
            .write_to(&mut out, format)
            .expect("encode");
    } else {
        image.write_to(&mut out, format).expect("encode");
    }
    out.into_inner()
}

pub const TRIANGLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// One indexed triangle with UVs, normals, a textured material and a sampler.
pub fn textured() -> Builder {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let normals = b.vec3(&[[0.0, 0.0, 2.0]; 3]);
    let uvs = b.accessor(&floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]), F32, "VEC2", 3);
    let indices = b.indices(&[0, 1, 2], U16);
    let png = picture(ImageFormat::Png);
    let view = b.view(&png, None);
    b.push(
        "images",
        json!({"bufferView": view, "mimeType": "image/png"}),
    );
    b.push(
        "samplers",
        json!({"wrapS": 33071, "wrapT": 33648, "magFilter": 9728, "minFilter": 9987}),
    );
    b.push("textures", json!({"source": 0, "sampler": 0}));
    b.push(
        "materials",
        json!({
            "name": "painted",
            "pbrMetallicRoughness": {
                "baseColorFactor": [0.5, 0.25, 1.0, 0.75],
                "baseColorTexture": {"index": 0},
                "metallicFactor": 0.25, "roughnessFactor": 0.5,
                "metallicRoughnessTexture": {"index": 0},
            },
            "normalTexture": {"index": 0, "scale": 0.5},
            "emissiveFactor": [1.0, 0.5, 0.0],
            "emissiveTexture": {"index": 0},
            "alphaMode": "MASK", "alphaCutoff": 0.25, "doubleSided": true,
        }),
    );
    b.place(json!({
        "attributes": {"POSITION": positions, "NORMAL": normals, "TEXCOORD_0": uvs},
        "indices": indices, "material": 0,
    }));
    b
}

/// A strip of two squares, from y = 0 to y = 2, bent at y = 1 by the second of
/// two joints. Nodes: 0 is the second joint, 1 the first, 2 the mesh, 3 holds
/// the skeleton and 4 has nothing to do with it. Clips: `wave` goes and comes
/// back, `snap` jumps.
pub fn bent() -> Builder {
    let mut b = Builder::new();
    let positions = b.vec3(&[
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
        [1., 2., 0.],
    ]);
    let normals = b.vec3(&[[0.0, 0.0, 1.0]; 6]);
    let indices = b.indices(&[0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5], U16);
    let joints: Vec<u8> = [[0, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]]
        .iter()
        .flat_map(|joints| [*joints; 2])
        .flatten()
        .collect();
    let joints = b.accessor(&joints, U8, "VEC4", 6);
    let weights = [
        [1.0, 0.0, 0.0, 0.0],
        [0.5, 0.5, 0.0, 0.0],
        [2.0, 0.0, 0.0, 0.0],
    ]
    .map(|weights: [f32; 4]| [weights; 2]);
    let weights = b.accessor(
        &floats(weights.as_flattened().as_flattened()),
        F32,
        "VEC4",
        6,
    );
    let mesh = b.push(
        "meshes",
        json!({"primitives": [{
            "attributes": {
                "POSITION": positions, "NORMAL": normals,
                "JOINTS_0": joints, "WEIGHTS_0": weights,
            },
            "indices": indices,
        }]}),
    );
    // The first joint is where the mesh begins, the second one 1 above it.
    let moved = |y: f32| {
        [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., y, 0., 1.,
        ]
    };
    let binds = [moved(0.0), moved(-1.0)];
    let binds = b.accessor(&floats(binds.as_flattened()), F32, "MAT4", 2);
    b.push(
        "skins",
        json!({"joints": [1, 0], "inverseBindMatrices": binds}),
    );

    b.push("nodes", json!({"translation": [0, 1, 0]}));
    b.push("nodes", json!({"children": [0]}));
    b.push(
        "nodes",
        json!({"name": "strip", "mesh": mesh, "skin": 0, "translation": [50, 0, 0]}),
    );
    b.push("nodes", json!({"translation": [10, 0, 0], "children": [1]}));
    b.push("nodes", json!({}));
    for node in [4, 2, 3] {
        b.root(node);
    }

    let half = std::f32::consts::FRAC_1_SQRT_2;
    let thirds = b.accessor(&floats(&[0.0, 0.5, 1.5]), F32, "SCALAR", 3);
    let turns = floats(&[0., 0., 0., 1., 0., 0., 2. * half, 2. * half, 0., 0., 0., 1.]);
    let turns = b.accessor(&turns, F32, "VEC4", 3);
    let sizes = b.vec3(&[[1.0; 3], [2.0; 3], [1.0; 3]]);
    let two = b.accessor(&floats(&[0.25, 1.0]), F32, "SCALAR", 2);
    let places = b.vec3(&[[0.0; 3], [3.0, 0.0, 0.0]]);
    b.push(
        "animations",
        json!({
            "name": "wave",
            "samplers": [
                {"input": thirds, "output": turns},
                {"input": thirds, "output": sizes, "interpolation": "LINEAR"},
            ],
            "channels": [
                {"sampler": 0, "target": {"node": 0, "path": "rotation"}},
                {"sampler": 1, "target": {"node": 1, "path": "scale"}},
            ],
        }),
    );
    b.push(
        "animations",
        json!({
            "name": "snap",
            "samplers": [{"input": two, "output": places, "interpolation": "STEP"}],
            "channels": [{"sampler": 0, "target": {"node": 3, "path": "translation"}}],
        }),
    );
    b
}
