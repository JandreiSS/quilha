// Halves a texture. Not part of the hot reload.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Varyings {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return Varyings(vec4f(ndc, 0.0, 1.0), vec2f(ndc.x, -ndc.y) * 0.5 + 0.5);
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4f {
    // Four samples, so that odd sizes do not skip any texel.
    let target_size = max(textureDimensions(source) / 2u, vec2u(1u));
    let d = 0.25 / vec2f(target_size);
    return 0.25 * (
        textureSampleLevel(source, source_sampler, in.uv + vec2f(-d.x, -d.y), 0.0)
        + textureSampleLevel(source, source_sampler, in.uv + vec2f(d.x, -d.y), 0.0)
        + textureSampleLevel(source, source_sampler, in.uv + vec2f(-d.x, d.y), 0.0)
        + textureSampleLevel(source, source_sampler, in.uv + vec2f(d.x, d.y), 0.0)
    );
}
