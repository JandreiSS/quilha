//! A number that stands for the content of a model, to tell whether what was
//! computed from it is still current.

use crate::{Instance, Material, Model, Primitive, Texture};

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
        } = self;
        let mut hash = Hash(0xcbf2_9ce4_8422_2325);

        hash.word(instances.len() as u64);
        for Instance {
            name: _,
            primitive,
            material,
            transform,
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
        hash.0
    }
}

/// FNV-1a over 8-byte words, which is much faster than over bytes in debug
/// builds.
struct Hash(u64);

impl Hash {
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
