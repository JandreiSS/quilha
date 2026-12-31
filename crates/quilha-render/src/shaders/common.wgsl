// What the renderer sends to every shader of the scene.

struct Globals {
    view_projection: mat4x4f,
    // Clip space to directions from the camera, without its position.
    sky_directions: mat4x4f,
    // w = 1: camera position. w = 0: direction to an orthographic camera.
    camera: vec4f,
    // w: what the exposure multiplies colors by
    to_sun: vec4f,
    // a: meters from the camera with shadows of the sun
    sun_color: vec4f,
    zenith: vec4f,
    // rgb: color, a: haze distance
    horizon: vec4f,
    ground: vec4f,
    // Diffuse light by the height of the normal: constant, linear and squared.
    irradiance: array<vec4f, 3>,
    // Meters ahead of the camera: dot(xyz, point) + w
    view_depth: vec4f,
    // xy: clusters per pixel, zw: scale and offset from log2(depth) to slices
    clusters: vec4f,
    // Meters per texel in each shadow map of the sun.
    cascade_texels: vec4f,
    // From the world to the clip space of each.
    sun_shadows: array<mat4x4f, 4>,
    // And of each map of the lamps.
    local_shadows: array<mat4x4f, 16>,
    // The next two are of the previous frame and have no jitter.
    previous_view_projection: mat4x4f,
    // Directions to clip space.
    previous_sky: mat4x4f,
    // xy: how far this frame is moved in clip space, less than a pixel. The
    // matrices of the camera include it. z: place in the sequence of noises,
    // w: 1 if there is a last picture
    jitter: vec4f,
    // x: exposure / the one of the history, y: pictures in the history,
    // z: 1 while joining the pictures of a still one, w: part of the light
    // that bloom spreads
    temporal: vec4f,
    // The next four are read through `view.wgsl`. World to right, up and back.
    view: mat4x4f,
    // Of what is drawn. xy: pixels, zw: 1 / pixels
    screen: vec4f,
    // xy: half of what fits in the picture, at 1 m or, if z is 0, anywhere
    lens: vec4f,
    // Meters ahead of the camera: (x + y * depth) / (z + w * depth)
    depth_range: vec4f,
    // rgb: part of the light that the air sends on, a: part of it that the air
    // takes away per meter
    fog: vec4f,
    // x: how much of what it sends on goes forward, from -1 to 1
    fog_shape: vec4f,
    // Of the rays that leave each pixel. x: how many pictures or, for
    // `paths.wgsl`, how many paths it followed before. Only for that one, y: how
    // many to follow now, z: as x, but only of those in the average so far
    paths: vec4f,
    // As `screen`, of the final picture, which may have more pixels.
    output: vec4f,
    // x: added to the mip of the textures of materials, y: pixels of the final
    // picture per pixel drawn, along a side
    detail: vec4f,
}

struct Instance {
    model: mat4x4f,
    normal: mat4x4f,
    // rgb: color, a: roughness. Both multiply the material.
    color: vec4f,
    // x: 1 to draw the grid, y: metallic, which multiplies the material
    options: vec4f,
    // rgb: added to the material
    emissive: vec4f,
    // `model` in the previous frame
    previous: mat4x4f,
    // x: first influence + 1, or 0 for what does not bend, y: first joint of its
    // pose, z: the same in the previous frame
    skin: vec4u,
    // What `surface_uv` needs
    tiling: vec4f,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;
// Of each vertex. xy: 4 joints of 16 bits, zw: how much it follows each, also of
// 16 bits, in parts of 32768
@group(0) @binding(14) var<storage, read> influences: array<vec4u>;
@group(0) @binding(15) var<storage, read> joints: array<mat4x4f>;

// Texture coordinates at the size of the material. With w = 0, `tiling.xy`
// multiplies them. Otherwise the mesh is a box, or one side of it, and `tiling.xyz`
// is how many times the texture fits in each of its axes.
fn surface_uv(tiling: vec4f, normal: vec3f, uv: vec2f) -> vec2f {
    let size = abs(normal);
    if tiling.w == 0.0 || (size.z >= size.x && size.z >= size.y) {
        return uv * tiling.xy;
    }
    return uv * select(tiling.xz, tiling.zy, size.x > size.y);
}

// What bends a vertex. `first` is `skin.y` or, for the previous frame, `skin.z`.
fn bend(skin: vec4u, first: u32, vertex: u32) -> mat4x4f {
    let influence = influences[skin.x - 1u + vertex];
    let low = influence & vec4u(0xffffu);
    let high = influence >> vec4u(16u);
    // The parts add up to exactly 1, so joints at rest change nothing.
    let weights = vec4f(vec4u(low.z, high.z, low.w, high.w)) / 32768.0;
    return joints[first + low.x] * weights.x
        + joints[first + high.x] * weights.y
        + joints[first + low.y] * weights.z
        + joints[first + high.y] * weights.w;
}

// Meters ahead of the camera.
fn view_depth(world: vec3f) -> f32 {
    return dot(globals.view_depth.xyz, world) + globals.view_depth.w;
}

// Color to store in the HDR texture. Its 16-bit numbers end at 65504: anything
// above would become infinite and break the tone curve.
fn expose(color: vec3f) -> vec3f {
    return min(color * globals.to_sun.w, vec3f(65000.0));
}

// Folds the sphere of directions into a square from -1 to 1.
fn pack_direction(direction: vec3f) -> vec2f {
    let flat = direction.xy / (abs(direction.x) + abs(direction.y) + abs(direction.z));
    let folded = (1.0 - abs(flat.yx)) * select(vec2f(-1.0), vec2f(1.0), flat >= vec2f(0.0));
    return select(folded, flat, direction.z >= 0.0);
}

// Opposite of `pack_direction`.
fn unpack_direction(flat: vec2f) -> vec3f {
    let z = 1.0 - abs(flat.x) - abs(flat.y);
    let fold = max(-z, 0.0);
    return normalize(vec3f(flat - select(vec2f(-fold), vec2f(fold), flat >= vec2f(0.0)), z));
}

// The direction of a pixel in the square of a probe. The border repeats what is
// across the edge, for the linear filter.
fn square_direction(position: vec2f, tile: i32) -> vec3f {
    let inner = tile - 2;
    var cell = vec2i(position) % tile - 1;
    if cell.x < 0 || cell.x >= inner {
        cell = vec2i(clamp(cell.x, 0, inner - 1), inner - 1 - cell.y);
    }
    if cell.y < 0 || cell.y >= inner {
        cell = vec2i(inner - 1 - cell.x, clamp(cell.y, 0, inner - 1));
    }
    return unpack_direction((vec2f(cell) + 0.5) / f32(inner) * 2.0 - 1.0);
}
