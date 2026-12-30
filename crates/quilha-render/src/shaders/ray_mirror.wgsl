// Shows on surfaces what they reflect, in view or not. Pixels follow one
// reflection per picture, which is joined to those of the pixels around and to the
// ones of the pictures before.

// Rougher surfaces have one ray for each 2 x 2 pixels: what they reflect changes
// little from one to the next.
const SPARSE = 0.4;
// And only few rays find what is this much brighter than the picture shows, which
// would leave grains.
const BRIGHTEST = 4.0;

struct Reflection {
    // Exposed. a: 1, or 0 without a ray
    @location(0) light: vec4f,
    // Meters to what is reflected.
    @location(1) distance: f32,
}

// How far from the plane of a surface a neighbor may be to share its reflections,
// in pixels.
const PLANE_REACH = 4.0;
// And how different its roughness.
const ROUGHNESS_REACH = 0.1;

// Whether this pixel of its square has a ray in this picture. `surface` is what
// `normals` has.
fn has_ray(pixel: vec2i, depth: f32, surface: vec4f) -> bool {
    // A still picture has the time for all of them.
    if globals.temporal.z == 1.0 {
        return true;
    }
    let turn = u32(globals.paths.x) & 3u;
    let chosen = (pixel & vec2i(~1)) + vec2i(vec2u(turn & 1u, (turn ^ (turn >> 1u)) & 1u));
    if all(pixel == chosen) || any(chosen >= vec2i(globals.screen.xy)) {
        return true;
    }
    // The ray of something else is of no use here. What is thin, or ends here, would
    // have none for many pictures.
    let other = textureLoad(depths, chosen, 0);
    if other == 0.0 || abs(textureLoad(normals, chosen, 0).z - surface.z) >= ROUGHNESS_REACH {
        return true;
    }
    let normal = (globals.view * vec4f(unpack_direction(surface.xy), 0.0)).xyz;
    let point = view_position(vec2f(pixel) + 0.5, depth);
    let away = view_position(vec2f(chosen) + 0.5, other) - point;
    return abs(dot(away, normal)) >= PLANE_REACH * pixel_size(-point.z);
}

@fragment
fn fs_mirror(@builtin(position) position: vec4f) -> Reflection {
    let pixel = vec2i(position.xy);
    let depth = textureLoad(depths, pixel, 0);
    let surface = textureLoad(normals, pixel, 0);
    let roughness = surface.z;
    if depth == 0.0 || (roughness > SPARSE && !has_ray(pixel, depth, surface)) {
        return Reflection(vec4f(0.0), 0.0);
    }
    let spot = spot_at(pixel, depth);
    let dice = even_dice(vec2u(pixel), 1u);
    let axes = axes_of(spot.normal);
    let alpha = roughness * roughness;
    let facet = axes * seen_microfacet(spot.to_camera * axes, alpha, dice.xy);
    var direction = reflect(-spot.to_camera, facet);
    // Some would go into the surface. No light comes from there.
    if dot(direction, spot.normal) <= 0.0 {
        direction = reflect(-spot.to_camera, spot.normal);
    }
    // Wide enough for the rays around to leave no gaps.
    let pixel_cone = 2.0 * globals.lens.y * globals.lens.z * globals.screen.w;
    let cone = pixel_cone + alpha * 0.25;
    let is_wide = roughness > SPARSE;
    let seen = seen_light(ray_start(spot), direction, spot.pixel, cone, is_wide, dice.zxy);
    var light = kept_light(seen.rgb);
    if is_wide {
        light *= min(1.0, BRIGHTEST / max(max(light.r, max(light.g, light.b)), 1e-6));
    }
    return Reflection(vec4f(light, 1.0), min(seen.a, 6e4));
}

// What `fs_mirror` found.
@group(1) @binding(3) var noisy: texture_2d<f32>;

// Rougher than these, a surface starts and ends to need more than one reflection.
const BLUR_START = 0.05;
const BLUR_END = 0.15;
// Very bright ones count less, or they would flicker by themselves. More of this
// takes from what a floor reflects of a window.
const BRIGHT_LOSS = 0.25;
// `fs_blur` of `reflections.wgsl`, for rays that some pixels do not have: averages
// those of 4 x 4 pixels of the same surface. With more than 2 pixels of `gap`, there
// is as much between the four squares of 2 x 2.
fn blurred(pixel: vec2f, gap: f32) -> vec4f {
    let own = textureLoad(noisy, vec2i(pixel), 0);
    let depth = textureLoad(depths, vec2i(pixel), 0);
    let surface = textureLoad(normals, vec2i(pixel), 0);
    let roughness = surface.z;
    if depth == 0.0 || roughness <= BLUR_START {
        return own;
    }
    let normal = (globals.view * vec4f(unpack_direction(surface.xy), 0.0)).xyz;
    let point = view_position(pixel, depth);
    let height = dot(point, normal);
    let reach = PLANE_REACH * 0.5 * gap * pixel_size(-point.z);

    // They start 2 pixels before this one in some pictures and 1 in others. Each
    // corner is where four of them meet.
    let first = pixel - 0.5 - 0.5 * gap + blur_shift(globals.paths.x);
    var sum = vec4f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let corner = first + gap * vec2f(f32(i & 1u), f32(i >> 1u));
        let uv = corner * globals.screen.zw;
        // In the order that all of them are gathered.
        let low = view_plane(corner - 0.5);
        let high = view_plane(corner + 0.5);
        let across = vec4f(low.x, high.x, high.x, low.x) * normal.x
            + vec4f(high.y, high.y, low.y, low.y) * normal.y;
        let near = textureGather(depths, linear_sampler, uv);
        let ahead = linear_depths(near);
        let away = across * view_scales(ahead) - ahead * normal.z - height;
        let other = textureGather(2, normals, linear_sampler, uv) - roughness;
        // The sky would be infinitely far.
        let same = select(saturate(1.0 - abs(away) / reach), vec4f(0.0), near == vec4f(0.0))
            * saturate(1.0 - abs(other) / ROUGHNESS_REACH);
        let r = textureGather(0, noisy, linear_sampler, uv);
        let g = textureGather(1, noisy, linear_sampler, uv);
        let b = textureGather(2, noisy, linear_sampler, uv);
        let known = textureGather(3, noisy, linear_sampler, uv) * same;
        let weight = known / (1.0 + BRIGHT_LOSS * max(r, max(g, b)));
        sum += vec4f(dot(r, weight), dot(g, weight), dot(b, weight), dot(weight, vec4f(1.0)));
    }
    if sum.a <= 0.0 {
        return own;
    }
    let joined = vec4f(sum.rgb / sum.a, 1.0);
    return mix(own, joined, smoothstep(BLUR_START, BLUR_END, roughness));
}

@fragment
fn fs_mirror_blur(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return blurred(position.xy, 2.0);
}

// From this roughness on, one blur leaves grains in what moves.
const GRAINY = 0.3;

// Once more, farther, where they would show.
@fragment
fn fs_mirror_spread(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    if textureLoad(normals, pixel, 0).z <= GRAINY {
        return textureLoad(noisy, pixel, 0);
    }
    return blurred(position.xy, 6.0);
}

@group(1) @binding(3) var motion: texture_2d<f32>;
// The reflections of this picture, after the blur, and their distances.
@group(1) @binding(4) var found: texture_2d<f32>;
@group(1) @binding(5) var distances: texture_2d<f32>;
// What this made of the last picture.
@group(1) @binding(6) var last: texture_2d<f32>;
@group(1) @binding(7) var last_guide: texture_2d<f32>;

struct Joined {
    // a: how much to trust it
    @location(0) light: vec4f,
    // The surface that has the reflection. xy: normal, z: meters ahead of the camera
    // or, in the sky, 0. a: how many pictures are joined
    @location(1) guide: vec4f,
}

// Pictures that a mirror and a rough surface join.
const LEAST_JOINED = 2.0;
const MOST_JOINED = 64.0;
// The roughness from which on they join the most.
const ROUGH = 0.35;
// How far from what is around a pixel its past may be, in standard deviations: in a
// mirror and in a rough surface, where what is around is noise.
const LEAST_SPREAD = 1.5;
const MOST_SPREAD = 4.0;
// With fewer neighbors than this on the same surface, they say little of it.
const ENOUGH_AROUND = 4.0;
// And as they do not tell what is old, fewer pictures are joined.
const MOST_JOINED_ALONE = 16.0;
// A rough reflection of fewer pictures than this is still too noisy to be trusted.
const TRUSTED_PICTURES = 4.0;

fn weighted(light: vec3f) -> vec4f {
    return vec4f(light, 1.0) / (1.0 + max(light.r, max(light.g, light.b)));
}

// `light` is weighted.
fn joined(light: vec3f, count: f32, rough: f32, normal: vec2f, ahead: f32) -> Joined {
    let scale = 1.0 - max(light.r, max(light.g, light.b));
    let whole = min(max(light, vec3f(0.0)) / max(scale, 1e-5), vec3f(65000.0));
    let trust = saturate(count / mix(1.0, TRUSTED_PICTURES, rough));
    return Joined(vec4f(whole, trust), vec4f(normal, ahead, count));
}

@fragment
fn fs_mirror_history(@builtin(position) position: vec4f) -> Joined {
    let pixel = vec2i(position.xy);
    let own = textureLoad(found, pixel, 0);
    let depth = textureLoad(depths, pixel, 0);
    // The pictures of a still one are joined later, all alike.
    if depth == 0.0 || globals.temporal.z == 1.0 {
        return Joined(own, vec4f(0.0));
    }
    let surface = textureLoad(normals, pixel, 0);
    let normal = unpack_direction(surface.xy);
    let ahead = linear_depth(depth);
    let rough = saturate(surface.z / ROUGH);
    let own_weighted = weighted(own.rgb).rgb;
    if globals.jitter.w == 0.0 {
        return joined(own_weighted, own.a, rough, surface.xy, ahead);
    }

    // What the same surface reflects around here now.
    let past = past_of(position.xy, depth, normal);
    var mean = vec3f(0.0);
    var squares = vec3f(0.0);
    var near_count = 0.0;
    let end = vec2i(globals.screen.xy) - 1;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(pixel + vec2i(x, y), vec2i(0), end);
            let other = textureLoad(found, at, 0);
            let other_ahead = linear_depth(max(textureLoad(depths, at, 0), 1e-9));
            if other.a > 0.0 && abs(other_ahead - ahead) <= past.reach {
                let near = weighted(other.rgb).rgb;
                mean += near;
                squares += near * near;
                near_count += 1.0;
            }
        }
    }

    // A mirror shows things that move in the picture as if they were behind it.
    let moved = textureLoad(motion, pixel, 0).xy;
    let along = view_direction(position.xy);
    let behind = view_position(position.xy, depth) + along * textureLoad(distances, pixel, 0).r;
    let clip = globals.previous_view_projection * vec4f(world_place(behind), 1.0);
    let mirrored = (clip.xy / max(clip.w, 1e-6) * vec2f(0.5, -0.5) + 0.5) * globals.screen.xy;
    let stayed = position.xy - moved * globals.screen.xy;
    let before = mix(mirrored, stayed, rough);

    // The same surface may be at another distance there.
    let reach = past.reach * (1.0 + 0.25 * min(length(before - stayed), 1e3));
    let corner = floor(before - 0.5);
    let part = before - 0.5 - corner;
    var old = vec3f(0.0);
    var count = 0.0;
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let side = vec2i(i & 1, i >> 1u);
        let at = vec2i(corner) + side;
        if any(at < vec2i(0)) || any(at > end) {
            continue;
        }
        let guide = textureLoad(last_guide, at, 0);
        if guide.a <= 0.0 || !is_same_surface(guide, normal, past.expected, reach) {
            continue;
        }
        let shares = select(1.0 - part, part, side == vec2i(1));
        let share = shares.x * shares.y;
        old += weighted(textureLoad(last, at, 0).rgb * globals.temporal.x).rgb * share;
        count += guide.a * share;
        total += share;
    }
    if total < 0.05 {
        return joined(own_weighted, own.a, rough, surface.xy, ahead);
    }
    old /= total;
    let most = select(MOST_JOINED, MOST_JOINED_ALONE, near_count < ENOUGH_AROUND);
    count = min(count / total + own.a, mix(LEAST_JOINED, most, rough));
    if near_count > 0.0 {
        mean /= near_count;
        squares /= near_count;
        let spread = mix(LEAST_SPREAD, MOST_SPREAD, rough) * sqrt(max(squares - mean * mean, vec3f(0.0))) + 1e-3;
        let clipped = clamp(old, mean - spread, mean + spread);
        old = mix(clipped, old, select(0.0, rough, near_count < ENOUGH_AROUND));
    }
    // Without a ray near, what was there before goes on.
    return joined(mix(old, own_weighted, own.a / max(count, 1.0)), count, rough, surface.xy, ahead);
}
