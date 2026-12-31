//! A number that stands for the content of a model, to tell whether what was
//! computed from it is still current.

use image::RgbaImage;

use crate::{
    Channel, Clip, Influence, Instance, Material, Model, Node, Placement, Primitive, Skin, Texture,
    Values,
};

impl Model {
    /// Same content, same number, on any system. Names are not content. It is
    /// not proof against a file made to collide.
    pub fn fingerprint(&self) -> u64 {
        // Every struct is opened in full: a new field does not compile until
        // someone decides how it counts.
        let Model {
            instances,
            primitives,
            materials,
            textures,
            images,
            nodes,
            skins,
            clips,
        } = self;
        let mut hash = Hash::default();

        hash.word(instances.len() as u64);
        for Instance {
            name: _,
            primitive,
            material,
            transform,
            skin: _, // Below.
        } in instances
        {
            hash.word(*primitive as u64);
            hash.word(*material as u64);
            hash.floats(transform.to_cols_array());
        }

        hash.word(primitives.len() as u64);
        for Primitive {
            positions,
            normals,
            uvs,
            indices,
            influences: _, // Below.
        } in primitives
        {
            hash.word(positions.len() as u64);
            hash.floats(positions.iter().flat_map(|v| v.to_array()));
            hash.word(normals.len() as u64);
            hash.floats(normals.iter().flat_map(|v| v.to_array()));
            hash.word(uvs.len() as u64);
            hash.floats(uvs.iter().flat_map(|v| v.to_array()));
            hash.word(indices.len() as u64);
            hash.halves(indices.iter().copied());
        }

        hash.word(materials.len() as u64);
        for Material {
            name: _,
            base_color,
            base_color_texture,
            metallic,
            roughness,
            metallic_roughness_texture,
            normal_texture,
            normal_scale,
            emissive,
            emissive_texture,
            alpha_cutoff,
            double_sided,
        } in materials
        {
            hash.floats(base_color.to_array());
            hash.floats(emissive.to_array());
            hash.floats([*metallic, *roughness, *normal_scale]);
            for texture in [
                base_color_texture,
                metallic_roughness_texture,
                normal_texture,
                emissive_texture,
            ] {
                // 0 for no texture.
                hash.word(texture.map_or(0, |index| index as u64 + 1));
            }
            hash.word(u64::from(alpha_cutoff.is_some()));
            hash.floats(*alpha_cutoff);
            hash.word(u64::from(*double_sided));
        }

        hash.word(textures.len() as u64);
        for &Texture {
            image,
            wrap_u,
            wrap_v,
            filter,
        } in textures
        {
            hash.word(image as u64);
            hash.word(wrap_u as u64);
            hash.word(wrap_v as u64);
            hash.word(filter as u64);
        }

        hash.word(images.len() as u64);
        for image in images {
            hash.word(u64::from(image.width()));
            hash.word(u64::from(image.height()));
            hash.bytes(image.as_raw());
        }

        // Rigid models keep the number they had before skins were read.
        if !skins.is_empty() {
            for instance in instances {
                // 0 for no skin.
                hash.word(instance.skin.map_or(0, |index| index as u64 + 1));
            }
            for primitive in primitives {
                hash.word(primitive.influences.len() as u64);
                for Influence { joints, weights } in &primitive.influences {
                    hash.halves(joints.map(u32::from));
                    hash.floats(*weights);
                }
            }
            hash.skeleton(nodes, skins);
            hash.clips(clips);
        }
        hash.0
    }
}

/// Makes a number for some content: the same number for the same content, on any
/// system. Not proof against what is made to collide.
#[derive(Default)]
pub struct Fingerprint(Hash);

impl Fingerprint {
    pub fn word(&mut self, word: u64) {
        self.0.word(word);
    }

    pub fn floats(&mut self, values: impl IntoIterator<Item = f32>) {
        self.0.floats(values);
    }

    pub fn image(&mut self, image: &RgbaImage) {
        self.0.word(u64::from(image.width()));
        self.0.word(u64::from(image.height()));
        self.0.bytes(image.as_raw());
    }

    pub fn number(&self) -> u64 {
        self.0.0
    }
}

/// FNV-1a over 8-byte words, which is much faster than over bytes in debug
/// builds.
struct Hash(u64);

impl Default for Hash {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hash {
    fn skeleton(&mut self, nodes: &[Node], skins: &[Skin]) {
        self.word(nodes.len() as u64);
        for Node {
            name: _,
            parent,
            rest,
        } in nodes
        {
            let Placement {
                translation,
                rotation,
                scale,
            } = rest;
            // 0 for no parent.
            self.word(parent.map_or(0, |index| index as u64 + 1));
            self.floats(translation.to_array());
            self.floats(rotation.to_array());
            self.floats(scale.to_array());
        }
        self.word(skins.len() as u64);
        for Skin {
            joints,
            inverse_binds,
        } in skins
        {
            self.word(joints.len() as u64);
            for joint in joints {
                self.word(*joint as u64);
            }
            self.floats(inverse_binds.iter().flat_map(|m| m.to_cols_array()));
        }
    }

    fn clips(&mut self, clips: &[Clip]) {
        self.word(clips.len() as u64);
        for Clip {
            name: _,
            duration,
            channels,
        } in clips
        {
            self.floats([*duration]);
            self.word(channels.len() as u64);
            for Channel {
                node,
                times,
                values,
                steps,
            } in channels
            {
                self.word(*node as u64);
                self.word(u64::from(*steps));
                self.word(times.len() as u64);
                self.floats(times.iter().copied());
                match values {
                    Values::Translation(values) => {
                        self.word(0);
                        self.floats(values.iter().flat_map(|v| v.to_array()));
                    }
                    Values::Rotation(values) => {
                        self.word(1);
                        self.floats(values.iter().flat_map(|v| v.to_array()));
                    }
                    Values::Scale(values) => {
                        self.word(2);
                        self.floats(values.iter().flat_map(|v| v.to_array()));
                    }
                }
            }
        }
    }

    fn word(&mut self, word: u64) {
        self.0 = (self.0 ^ word).wrapping_mul(0x0100_0000_01b3);
        // A product only carries upwards. Without this, flipping the top bit of
        // two words (the sign of two floats) would cancel out.
        self.0 ^= self.0 >> 32;
    }

    /// Two values in each word. The caller hashes how many there are.
    fn halves(&mut self, values: impl IntoIterator<Item = u32>) {
        let mut values = values.into_iter();
        while let Some(low) = values.next() {
            let high = values.next().unwrap_or(0);
            self.word(u64::from(low) | u64::from(high) << 32);
        }
    }

    fn floats(&mut self, values: impl IntoIterator<Item = f32>) {
        // Adding zero turns -0.0 into 0.0.
        self.halves(values.into_iter().map(|value| (value + 0.0).to_bits()));
    }

    fn bytes(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.word(u64::from_le_bytes(*word));
        }
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.word(u64::from_le_bytes(last));
    }
}
