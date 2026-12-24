// Part of the light from around that reaches each pixel, from 0 to 1: what is
// close to it in the picture may block the rest. From Jimenez et al. 2016,
// "Practical Realtime Strategies for Accurate Indirect Occlusion".

@group(1) @binding(1) var depths: texture_depth_2d;
@group(1) @binding(2) var normals: texture_2d<f32>;

// Directions looked at in the picture, each to both sides.
const SLICES = 2;
// Readings to each side.
const STEPS = 3;
// Meters. What is farther blocks nothing, and it starts to fade at a part of it.
const RADIUS = 0.5;
const FADE_START = 0.4;
// Largest radius, as a part of the height of the picture. Very close to the
// camera, distant readings would be slow and too far apart.
const LARGEST_RADIUS = 0.1;

const HALF_PI = 1.5707964;

// Light between the view direction and `horizon`, by the cosine of the angle to
// a normal at `tilt`.
fn arc(horizon: f32, tilt: f32) -> f32 {
    return (cos(tilt) + 2.0 * horizon * sin(tilt) - cos(2.0 * horizon - tilt)) * 0.25;
}

// Where to look for what blocks the light.
struct Slice {
    pixel: vec2f,
    // In the picture, with Y up.
    direction: vec2f,
    point: vec3f,
    to_camera: vec3f,
    // The slice is a plane that has `to_camera` and `side`, and crosses `axis`.
    side: vec3f,
    axis: vec3f,
    // Brings what is beside the slice into it, along the surface.
    slide: vec3f,
    // Moves the readings, as a part of the space between them.
    start: f32,
}

// Cosine of the angle from the view direction to the highest thing found in
// `radius` pixels to a side of the slice, 1 or -1. It starts at `lowest`, the
// plane of the surface.
fn find_horizon(slice: Slice, radius: f32, sign: f32, lowest: f32) -> f32 {
    let direction = slice.direction * vec2f(sign, -sign);
    var horizon = lowest;
    for (var i = 0; i < STEPS; i++) {
        // Closer together near the pixel, where they matter the most.
        let along = (f32(i) + slice.start) / f32(STEPS);
        // At least the next pixel.
        let offset = direction * (radius * along * along + 1.0);
        let place = floor(slice.pixel + offset) + 0.5;
        if any(place < vec2f(0.0)) || any(place > globals.screen.xy) {
            break;
        }
        let depth = textureLoad(depths, vec2i(place), 0);
        // Nothing but the sky.
        if depth == 0.0 {
            continue;
        }
        let delta = view_position(place, depth) - slice.point;
        let part = saturate((1.0 - length(delta) / RADIUS) / (1.0 - FADE_START));
        // Pixels are not exactly in the slice. Without this, surfaces seen at a
        // grazing angle would shade themselves.
        let inside = delta - slice.slide * dot(delta, slice.axis);
        if dot(inside, slice.side) * sign <= 0.0 {
            continue;
        }
        let height = dot(inside, slice.to_camera) / length(inside);
        horizon = max(horizon, mix(lowest, height, part));
    }
    return horizon;
}

// Turn of the slices and start of the readings, from 0 to 1. Any 4 x 4 pixels
// have 16 turns, so their average in `fs_blur` has no pattern. Each picture that
// is joined moves them by a part of the golden ratio, or of its square.
fn noise(pixel: vec2u) -> vec2f {
    let turn = f32((((pixel.x + pixel.y) & 3u) << 2u) + (pixel.x & 3u)) / 16.0;
    let start = f32((pixel.y - pixel.x) & 3u) / 4.0;
    let moved = fract(globals.jitter.z * vec2f(0.618034, 0.381966));
    return fract(vec2f(turn + moved.x / 16.0, start + moved.y));
}

@fragment
fn fs_occlusion(@builtin(position) position: vec4f) -> @location(0) f32 {
    let pixel = position.xy;
    let depth = textureLoad(depths, vec2i(pixel), 0);
    if depth == 0.0 {
        return 1.0;
    }
    let point = view_position(pixel, depth);
    let to_camera = -view_direction(pixel);
    let packed = textureLoad(normals, vec2i(pixel), 0).xy;
    let normal = (globals.view * vec4f(unpack_direction(packed), 0.0)).xyz;
    let radius = min(RADIUS / pixel_size(-point.z), LARGEST_RADIUS * globals.screen.y);

    let random = noise(vec2u(pixel));
    var light = 0.0;
    var open = 0.0;
    for (var i = 0; i < SLICES; i++) {
        let angle = (f32(i) + random.x) * 2.0 * HALF_PI / f32(SLICES);
        let direction = vec2f(cos(angle), sin(angle));
        // The plane of this slice has the view direction and `side`.
        let side = vec3f(direction, 0.0) - to_camera * dot(direction, to_camera.xy);
        let axis = normalize(cross(side, to_camera));
        let in_slice = normal - axis * dot(normal, axis);
        let weight = length(in_slice);
        if weight < 1e-3 {
            continue;
        }
        let tilt = sign(dot(side, in_slice)) * acos(saturate(dot(in_slice, to_camera) / weight));

        let slide = (axis - normal * dot(axis, normal)) / (weight * weight);
        let slice = Slice(pixel, direction, point, to_camera, side, axis, slide, random.y);
        let ahead = find_horizon(slice, radius, 1.0, cos(tilt + HALF_PI));
        let behind = find_horizon(slice, radius, -1.0, cos(tilt - HALF_PI));
        light += weight * (arc(acos(clamp(ahead, -1.0, 1.0)), tilt)
            + arc(-acos(clamp(behind, -1.0, 1.0)), tilt));
        // The same with nothing in the way. Its average is 1 only with many
        // slices, so dividing by it keeps open surfaces free of noise.
        open += weight * (cos(tilt) + tilt * sin(tilt));
    }
    return saturate(light / max(open, 1e-4));
}

// The noisy result of `fs_occlusion`.
@group(1) @binding(0) var linear_sampler: sampler;
@group(1) @binding(3) var occlusion: texture_2d<f32>;

// How far from the plane of the surface a neighbor may be, in pixels.
const PLANE_REACH = 4.0;

// Averages 4 x 4 pixels of the same surface, which removes the noise.
@fragment
fn fs_blur(@builtin(position) position: vec4f) -> @location(0) f32 {
    let pixel = position.xy;
    let depth = textureLoad(depths, vec2i(pixel), 0);
    if depth == 0.0 {
        return 1.0;
    }
    let point = view_position(pixel, depth);
    let packed = textureLoad(normals, vec2i(pixel), 0).xy;
    let normal = (globals.view * vec4f(unpack_direction(packed), 0.0)).xyz;
    let height = dot(point, normal);
    let reach = PLANE_REACH * pixel_size(-point.z);

    // No pixel is in the middle of 4 x 4: they start 2 before it in a picture
    // and 1 before it in the next. Each corner is where four of them meet.
    let first = pixel - 1.5 + f32(u32(globals.jitter.z) & 1u);
    var sum = vec2f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let corner = first + 2.0 * vec2f(f32(i & 1u), f32(i >> 1u));
        let uv = corner * globals.screen.zw;
        // In the order that both are gathered.
        let low = view_plane(corner - 0.5);
        let high = view_plane(corner + 0.5);
        let across = vec4f(low.x, high.x, high.x, low.x) * normal.x
            + vec4f(high.y, high.y, low.y, low.y) * normal.y;
        let near = textureGather(depths, linear_sampler, uv);
        let ahead = linear_depths(near);
        let away = across * view_scales(ahead) - ahead * normal.z - height;
        // The sky would be infinitely far.
        let weight = select(saturate(1.0 - abs(away) / reach), vec4f(0.0), near == vec4f(0.0));
        let found = textureGather(0, occlusion, linear_sampler, uv);
        sum += vec2f(dot(found, weight), dot(weight, vec4f(1.0)));
    }
    return sum.x / sum.y;
}
