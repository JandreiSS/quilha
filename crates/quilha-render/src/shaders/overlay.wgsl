// Text and boxes over the finished picture.

// Red: glyphs, green: the same with their outlines
@group(1) @binding(1) var letters: texture_2d<f32>;

// Kinds of shapes. The third one is the outline of a glyph.
const BOX = 0.0;
const GLYPH = 1.0;

struct Varyings {
    @builtin(position) position: vec4f,
    // Pixels from the top left of the shape.
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) size: vec2f,
    @location(2) @interpolate(flat) color: vec4f,
    @location(3) @interpolate(flat) detail: vec4f,
}

@vertex
fn vs_main(
    @builtin(vertex_index) index: u32,
    // In pixels. xy: top left, zw: size
    @location(0) place: vec4f,
    @location(1) color: vec4f,
    // xy: top left in `letters`, z: radius of the corners, w: kind
    @location(2) detail: vec4f,
) -> Varyings {
    // Room for the smooth edge of boxes.
    let margin = select(0.0, 1.0, detail.w == BOX);
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let at = corner * (place.zw + 2.0 * margin) - margin;
    let uv = (place.xy + at) * globals.screen.zw;
    let position = vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
    return Varyings(position, at, place.zw, color, detail);
}

// Part of a pixel inside of a box with round corners.
fn box_cover(at: vec2f, size: vec2f, radius: f32) -> f32 {
    let beyond = abs(at - size * 0.5) - size * 0.5 + radius;
    let distance = length(max(beyond, vec2f(0.0))) + min(max(beyond.x, beyond.y), 0.0) - radius;
    return saturate(0.5 - distance);
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4f {
    var cover: f32;
    if in.detail.w == BOX {
        cover = box_cover(in.at, in.size, in.detail.z);
    } else {
        let texel = textureLoad(letters, vec2i(in.detail.xy + in.at), 0);
        cover = select(texel.g, texel.r, in.detail.w == GLYPH);
    }
    return vec4f(saturate(in.color.rgb), saturate(in.color.a) * cover);
}
