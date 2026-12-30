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

// Where the look through a pixel starts: the camera or, without perspective,
// where drawing starts.
fn view_start(pixel: vec2f) -> vec3f {
    return view_position(pixel, 1.0) * (1.0 - globals.lens.z);
}

// From view space to the world.
fn world_direction(direction: vec3f) -> vec3f {
    return (vec4f(direction, 0.0) * globals.view).xyz;
}

fn world_place(point: vec3f) -> vec3f {
    return world_direction(point - globals.view[3].xyz);
}

// Opposite of `view_position`: the pixel and the depth of a place in front of
// the camera.
fn picture_place(point: vec3f) -> vec3f {
    let ahead = -point.z;
    let ndc = point.xy / (globals.lens.xy * view_scale(ahead)) + globals.jitter.xy;
    let range = globals.depth_range;
    let depth = (range.x - range.z * ahead) / (range.w * ahead - range.y);
    return vec3f((ndc * vec2f(0.5, -0.5) + 0.5) * globals.screen.xy, depth);
}

// Where the blurs of 4 x 4 pixels start in this picture, 0 or 1 pixel later. It
// goes every other picture, as the jitter does from the left to the right half of a
// pixel. With fewer pixels drawn than the final picture has, each of its columns
// would mostly see one of the two, which shows as stripes. There it goes 0, 1, 1, 0,
// which keeps in step with neither side of `fine_jitter`, in `temporal.rs`.
fn blur_shift(picture: f32) -> f32 {
    let count = u32(picture);
    return f32(select(count, (count + 1u) >> 1u, globals.detail.y > 1.0) & 1u);
}
