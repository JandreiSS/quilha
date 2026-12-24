// Turns what a probe sees to its six sides into what `baked.wgsl` reads: the
// light and distances of a volume, and the blurred pictures of reflections.

// These must match `light.rs`.
const IRRADIANCE_TILE: i32 = 8;
const DISTANCE_TILE: i32 = 16;
// How narrow the look of each distance is. From Majercik et al. 2019.
const DISTANCE_FOCUS: f32 = 50.0;
// A probe that sees more of the back of things than this is inside of one.
const MOST_BACKS: f32 = 0.25;

struct Task {
    // Meters where the pictures start.
    near: f32,
    // The longest distance to keep.
    reach: f32,
}

@group(0) @binding(0) var<uniform> task: Task;
// The faces of a cube map.
@group(0) @binding(1) var colors: texture_2d_array<f32>;
@group(0) @binding(2) var depths: texture_depth_2d_array;
// For the next two, what they shrink or blur.
@group(0) @binding(3) var picture: texture_cube<f32>;
@group(0) @binding(4) var picture_sampler: sampler;

// Towards a place on a face, from -1 to 1 to the right and down. Not of length 1.
fn cube_direction(face: u32, place: vec2f) -> vec3f {
    switch face {
        case 0u: { return vec3f(1.0, -place.y, -place.x); }
        case 1u: { return vec3f(-1.0, -place.y, place.x); }
        case 2u: { return vec3f(place.x, 1.0, place.y); }
        case 3u: { return vec3f(place.x, -1.0, -place.y); }
        case 4u: { return vec3f(place.x, -place.y, 1.0); }
        default: { return vec3f(-place.x, -place.y, -1.0); }
    }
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

@fragment
fn fs_irradiance(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let normal = square_direction(position.xy, IRRADIANCE_TILE);
    let side = textureDimensions(colors).x;
    var light = vec3f(0.0);
    var total = 0.0;
    var fronts = 0.0;
    var all = 0.0;
    for (var face = 0u; face < 6u; face++) {
        for (var y = 0u; y < side; y++) {
            for (var x = 0u; x < side; x++) {
                let direction = cube_direction(face, (vec2f(vec2u(x, y)) + 0.5) / f32(side) * 2.0 - 1.0);
                let color = textureLoad(colors, vec2u(x, y), face, 0);
                // Pixels far from the center of a face are seen smaller.
                let closeness = inverseSqrt(dot(direction, direction));
                let size = closeness * closeness * closeness;
                let weight = size * max(dot(direction, normal) * closeness, 0.0);
                light += color.rgb * weight;
                total += weight;
                fronts += size * color.a;
                all += size;
            }
        }
    }
    if fronts < all * (1.0 - MOST_BACKS) {
        return vec4f(0.0);
    }
    return vec4f(min(light / total, vec3f(65000.0)), 1.0);
}

@fragment
fn fs_distances(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let center = square_direction(position.xy, DISTANCE_TILE);
    let side = textureDimensions(depths).x;
    var sum = vec2f(0.0);
    var total = 0.0;
    for (var face = 0u; face < 6u; face++) {
        for (var y = 0u; y < side; y++) {
            for (var x = 0u; x < side; x++) {
                let direction = cube_direction(face, (vec2f(vec2u(x, y)) + 0.5) / f32(side) * 2.0 - 1.0);
                let closeness = inverseSqrt(dot(direction, direction));
                let along = dot(direction, center) * closeness;
                if along <= 0.8 {
                    continue;
                }
                let ahead = task.near / max(textureLoad(depths, vec2u(x, y), face, 0), 1e-9);
                let distance = min(ahead / closeness, task.reach);
                let weight = closeness * closeness * closeness * pow(along, DISTANCE_FOCUS);
                sum += vec2f(distance, distance * distance) * weight;
                total += weight;
            }
        }
    }
    return vec4f(sum / total, 0.0, 1.0);
}

// These must match `light.rs` and `bake.rs`.
const PICTURE_SIZE: f32 = 512.0;
const PICTURE_LODS: f32 = 10.0;
const REFLECTION_SIZE: f32 = 128.0;
const REFLECTION_LODS: f32 = 5.0;
const BLUR_SAMPLES: u32 = 1024u;

struct FaceVaryings {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) face: u32,
    @location(1) @interpolate(flat) lod: f32,
}

// Each instance is a face of a mip of a cube map, the ones of a mip together.
@vertex
fn vs_face(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> FaceVaryings {
    return FaceVaryings(corner(index), instance % 6u, f32(instance / 6u));
}

// `picture` is a mip and this is the next, with half the size: right between
// 4 pixels, the linear filter gives their average.
@fragment
fn fs_shrink(in: FaceVaryings) -> @location(0) vec4f {
    let size = PICTURE_SIZE / exp2(in.lod);
    let direction = cube_direction(in.face, in.position.xy / size * 2.0 - 1.0);
    return textureSampleLevel(picture, picture_sampler, direction, 0.0);
}

// What a surface of a roughness reflects of a picture, when seen from where it
// reflects to.
@fragment
fn fs_blur(in: FaceVaryings) -> @location(0) vec4f {
    let size = REFLECTION_SIZE / exp2(in.lod);
    let normal = normalize(cube_direction(in.face, in.position.xy / size * 2.0 - 1.0));
    // The mip with pixels as large as these.
    let own_lod = log2(PICTURE_SIZE / size);
    if in.lod == 0.0 {
        return vec4f(textureSampleLevel(picture, picture_sampler, normal, own_lod).rgb, 1.0);
    }
    let roughness = in.lod / REFLECTION_LODS;
    let alpha = roughness * roughness;
    let helper = select(vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), abs(normal.z) > 0.9);
    let right = normalize(cross(helper, normal));
    let up = cross(normal, right);
    let pixel = 4.0 * PI / (6.0 * PICTURE_SIZE * PICTURE_SIZE);
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = 0u; i < BLUR_SAMPLES; i++) {
        let facet = sample_microfacet(i, BLUR_SAMPLES, alpha);
        let light = 2.0 * facet.z * facet - vec3f(0.0, 0.0, 1.0);
        if light.z <= 0.0 {
            continue;
        }
        // Each sample stands for the light of all the directions closest to it,
        // so a small lamp leaves no dots. From Krivanek and Colbert 2008.
        let chance = distribution(vec3f(0.0, 0.0, 1.0), facet, alpha) * 0.25;
        let share = 1.0 / (f32(BLUR_SAMPLES) * chance);
        let lod = clamp(0.5 * log2(share / pixel) + 1.0, 0.0, PICTURE_LODS - 1.0);
        let direction = right * light.x + up * light.y + normal * light.z;
        sum += textureSampleLevel(picture, picture_sampler, direction, lod).rgb * light.z;
        total += light.z;
    }
    return vec4f(min(sum / total, vec3f(65000.0)), 1.0);
}
