// Flat images over the finished picture.

// Colors are already multiplied by their alpha. One layer for each frame, so that
// none leaks into the others.
@group(0) @binding(0) var image: texture_2d_array<f32>;
@group(0) @binding(1) var image_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    // x: frame, y: 1 to keep hard pixels
    @location(2) @interpolate(flat) detail: vec2u,
}

@vertex
fn vs_main(
    @builtin(vertex_index) index: u32,
    // The center and the sides of the square: x, y and w of clip space.
    @location(0) center: vec3f,
    @location(1) right: vec3f,
    @location(2) up: vec3f,
    // Without alpha, it adds to what is behind.
    @location(3) color: vec4f,
    @location(4) detail: vec2u,
) -> Varyings {
    let uv = vec2f(f32(index & 1u), f32(index >> 1u));
    let place = center + right * (uv.x - 0.5) + up * (0.5 - uv.y);
    // Half way in depth: neither the near nor the far plane cuts it.
    return Varyings(vec4f(place.xy, 0.5 * place.z, place.z), uv, color, detail);
}

// Where to read so that texels are flat and only blend along the pixel where
// they meet, at any scale. When reduced, it is `uv` itself.
fn hard_pixels(uv: vec2f, dx: vec2f, dy: vec2f) -> vec2f {
    let size = vec2f(textureDimensions(image));
    let texel = uv * size;
    let texels_per_pixel = sqrt(dx * dx + dy * dy) * size;
    let seam = floor(texel + 0.5);
    let blend = clamp(
        (texel - seam) / clamp(texels_per_pixel, vec2f(1e-5), vec2f(1.0)),
        vec2f(-0.5),
        vec2f(0.5),
    );
    return select((seam + blend) / size, uv, texels_per_pixel >= vec2f(1.0));
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4f {
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let uv = select(in.uv, hard_pixels(in.uv, dx, dy), in.detail.y == 1u);
    return textureSampleGrad(image, image_sampler, uv, in.detail.x, dx, dy) * in.color;
}
