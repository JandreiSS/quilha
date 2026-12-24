// The surface of a mesh.

// Reads textures a little sharper than one picture alone could take, as each
// pixel is the average of many.
const MIP_BIAS = -0.5;

struct Material {
    base_color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
}

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_color_texture: texture_2d<f32>;
@group(1) @binding(2) var base_color_sampler: sampler;
// Roughness in green, metallic in blue.
@group(1) @binding(3) var metallic_roughness_texture: texture_2d<f32>;
@group(1) @binding(4) var metallic_roughness_sampler: sampler;
@group(1) @binding(5) var normal_texture: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
@group(1) @binding(7) var emissive_texture: texture_2d<f32>;
@group(1) @binding(8) var emissive_sampler: sampler;

fn sample(image: texture_2d<f32>, image_sampler: sampler, uv: vec2f) -> vec4f {
    return textureSampleBias(image, image_sampler, uv, MIP_BIAS);
}
