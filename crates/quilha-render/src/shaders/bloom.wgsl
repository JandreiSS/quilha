// Spreads light around bright things, as a lens does. The picture is halved
// many times and then added back from the smallest, each one a wider blur.

@group(1) @binding(0) var linear_sampler: sampler;
// The picture to halve, or the wider blur to add.
@group(1) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(2) var finer: texture_2d<f32>;

// Part of the light that goes on to the next, wider blur.
const WIDER_PART = 0.75;

fn read(uv: vec2f, x: f32, y: f32) -> vec3f {
    let offset = vec2f(x, y) / vec2f(textureDimensions(picture));
    return textureSampleLevel(picture, linear_sampler, uv + offset, 0.0).rgb;
}

// Five squares of 4 x 4 texels that overlap, which hides the texels of the
// smaller picture and keeps it steady in motion. From Jimenez's "Next
// Generation Post Processing in Call of Duty: Advanced Warfare".
@fragment
fn fs_down(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let half_size = max(vec2u(1), textureDimensions(picture) / 2);
    let uv = position.xy / vec2f(half_size);
    let inner = read(uv, -1.0, -1.0) + read(uv, 1.0, -1.0) + read(uv, -1.0, 1.0)
        + read(uv, 1.0, 1.0);
    let sides = read(uv, 0.0, -2.0) + read(uv, -2.0, 0.0) + read(uv, 2.0, 0.0)
        + read(uv, 0.0, 2.0);
    let corners = read(uv, -2.0, -2.0) + read(uv, 2.0, -2.0) + read(uv, -2.0, 2.0)
        + read(uv, 2.0, 2.0);
    let color = (4.0 * (inner + read(uv, 0.0, 0.0)) + 2.0 * sides + corners) / 32.0;
    return vec4f(color, 1.0);
}

@fragment
fn fs_up(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let uv = position.xy / vec2f(textureDimensions(finer));
    let sides = read(uv, 0.0, -1.0) + read(uv, -1.0, 0.0) + read(uv, 1.0, 0.0)
        + read(uv, 0.0, 1.0);
    let corners = read(uv, -1.0, -1.0) + read(uv, 1.0, -1.0) + read(uv, -1.0, 1.0)
        + read(uv, 1.0, 1.0);
    let wider = (4.0 * read(uv, 0.0, 0.0) + 2.0 * sides + corners) / 16.0;
    let color = textureLoad(finer, vec2i(position.xy), 0).rgb;
    return vec4f(mix(color, wider, WIDER_PART), 1.0);
}
