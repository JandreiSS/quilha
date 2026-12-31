// Draws the scene as a light sees it. Only the depth is kept.

@group(0) @binding(0) var<uniform> light_view: mat4x4f;

struct Caster {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @builtin(instance_index) index: u32,
    @builtin(vertex_index) vertex: u32,
) -> Caster {
    let skin = instances[index].skin;
    var place = vec4f(position, 1.0);
    if skin.x != 0u {
        place = bend(skin, skin.y, vertex) * place;
    }
    let world = instances[index].model * place;
    return Caster(light_view * world, surface_uv(instances[index].tiling, normal, uv));
}

// Only for materials with holes.
@fragment
fn fs_cutout(in: Caster) {
    let alpha = material.base_color.a * textureSample(base_color_texture, base_color_sampler, in.uv).a;
    if alpha < material.alpha_cutoff {
        discard;
    }
}
