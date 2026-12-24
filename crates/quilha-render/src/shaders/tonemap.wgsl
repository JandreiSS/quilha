// Turns the HDR picture into display colors.

@group(0) @binding(0) var hdr: texture_multisampled_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4f(ndc, 0.0, 1.0);
}

fn tonemap(color: vec3f) -> vec3f {
    // Narkowicz's fit of the ACES curve.
    let mapped = color * (2.51 * color + 0.03) / (color * (2.43 * color + 0.59) + 0.14);
    return clamp(mapped, vec3f(0.0), vec3f(1.0));
}

// Each sample goes through the curve before the average. The other way around,
// the edges of anything very bright would be jagged.
@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let samples = textureNumSamples(hdr);
    var sum = vec3f(0.0);
    for (var i = 0u; i < samples; i++) {
        sum += tonemap(textureLoad(hdr, pixel, i).rgb);
    }
    return vec4f(sum / f32(samples), 1.0);
}
