// Adds the new picture to the ones before it. Each is drawn a fraction of a
// pixel apart, so together they have smooth edges.

@group(1) @binding(0) var hdr: texture_2d<f32>;
@group(1) @binding(1) var history: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4f(ndc, 0.0, 1.0);
}

// Very bright samples count less, or the edges around them would be jagged:
// the tone curve only comes after the average.
fn sample_weight(color: vec3f) -> f32 {
    return 1.0 / (1.0 + max(color.r, max(color.g, color.b)));
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    // A number that is not finite would never leave the history.
    let color = clamp(textureLoad(hdr, pixel, 0).rgb, vec3f(0.0), vec3f(65000.0));
    let weight = sample_weight(color);
    let count = globals.temporal.y;
    if count == 0.0 {
        return vec4f(color, weight);
    }
    // The average so far, with the average weight in alpha.
    let average = textureLoad(history, pixel, 0);
    let before = average.a * count;
    let total = before + weight;
    return vec4f((average.rgb * before + color * weight) / total, total / (count + 1.0));
}
