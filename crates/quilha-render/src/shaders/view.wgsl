// From pixels and the depth texture back to places, for effects that work on
// the picture. In view space, whose axes point to the right, up and back.
// Nothing else needs to know the projection of the camera.

// Meters ahead of the camera.
fn linear_depth(depth: f32) -> f32 {
    return linear_depths(vec4f(depth)).x;
}

// The same for four depths.
fn linear_depths(depths: vec4f) -> vec4f {
    let range = globals.depth_range;
    return (range.x + range.y * depths) / (range.z + range.w * depths);
}

// How much more fits in the picture at this distance than at 1 m.
fn view_scale(ahead: f32) -> f32 {
    return view_scales(vec4f(ahead)).x;
}

fn view_scales(ahead: vec4f) -> vec4f {
    return mix(vec4f(1.0), ahead, globals.lens.z);
}

// To the right and up of the center, at 1 m. `pixel` is 0.5 in the center of
// the first one.
fn view_plane(pixel: vec2f) -> vec2f {
    let ndc = pixel * globals.screen.zw * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    return (ndc - globals.jitter.xy) * globals.lens.xy;
}

fn view_position(pixel: vec2f, depth: f32) -> vec3f {
    let ahead = linear_depth(depth);
    return vec3f(view_plane(pixel) * view_scale(ahead), -ahead);
}

// Away from the camera.
fn view_direction(pixel: vec2f) -> vec3f {
    return normalize(vec3f(view_plane(pixel) * globals.lens.z, -1.0));
}

// Meters from one pixel to the next.
fn pixel_size(ahead: f32) -> f32 {
    return 2.0 * globals.lens.y * view_scale(ahead) * globals.screen.w;
}

// Opposite of `pack_direction` in `prepass.wgsl`.
fn unpack_direction(flat: vec2f) -> vec3f {
    let z = 1.0 - abs(flat.x) - abs(flat.y);
    let fold = max(-z, 0.0);
    return normalize(vec3f(flat - select(vec2f(-fold), vec2f(fold), flat >= vec2f(0.0)), z));
}
