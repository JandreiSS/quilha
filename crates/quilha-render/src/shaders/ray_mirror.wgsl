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

// Whether this pixel of its square has the ray in this picture.
fn has_ray(pixel: vec2u) -> bool {
    // A still picture has the time for all of them.
    if globals.temporal.z == 1.0 {
        return true;
    }
    let turn = u32(globals.paths.x) & 3u;
    return all((pixel & vec2u(1u)) == vec2u(turn & 1u, (turn ^ (turn >> 1u)) & 1u));
}

@fragment
fn fs_mirror(@builtin(position) position: vec4f) -> Reflection {
    let pixel = vec2i(position.xy);
    let depth = textureLoad(depths, pixel, 0);
    let roughness = textureLoad(normals, pixel, 0).z;
    if depth == 0.0 || (roughness > SPARSE && !has_ray(vec2u(pixel))) {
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
// How far from the plane of the surface a neighbor may be, in pixels.
const PLANE_REACH = 4.0;
// And how different its roughness.
const ROUGHNESS_REACH = 0.1;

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

    // They start 2 pixels before this one in a picture and 1 in the next. Each
    // corner is where four of them meet.
    let first = pixel - 0.5 - 0.5 * gap + f32(u32(globals.paths.x) & 1u);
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

// Pictures that a mirror and a rough surface join.
const LEAST_JOINED = 2.0;
const MOST_JOINED = 64.0;
// The roughness from which on they join the most.
const ROUGH = 0.35;
// How far from what is around a pixel its past may be, in standard deviations: in a
// mirror and in a rough surface, where what is around is noise.
const LEAST_SPREAD = 1.5;
const MOST_SPREAD = 4.0;

fn weighted(light: vec3f) -> vec4f {
    return vec4f(light, 1.0) / (1.0 + max(light.r, max(light.g, light.b)));
}

@fragment
fn fs_mirror_history(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let own = textureLoad(found, pixel, 0);
    let depth = textureLoad(depths, pixel, 0);
    let roughness = textureLoad(normals, pixel, 0).z;
    // The pictures of a still one are joined later, all alike.
    if depth == 0.0 || globals.jitter.w == 0.0 || globals.temporal.z == 1.0 {
        return own;
    }

    var mean = vec3f(0.0);
    var squares = vec3f(0.0);
    var count = 0.0;
    let end = vec2i(globals.screen.xy) - 1;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let other = textureLoad(found, clamp(pixel + vec2i(x, y), vec2i(0), end), 0);
            if other.a > 0.0 {
                let near = weighted(other.rgb).rgb;
                mean += near;
                squares += near * near;
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return own;
    }
    mean /= count;
    squares /= count;
    let rough = saturate(roughness / ROUGH);
    let spread = mix(LEAST_SPREAD, MOST_SPREAD, rough) * sqrt(max(squares - mean * mean, vec3f(0.0))) + 1e-3;

    // A mirror shows things that move in the picture as if they were behind it.
    let moved = textureLoad(motion, pixel, 0).xy;
    let along = view_direction(position.xy);
    let behind = view_position(position.xy, depth) + along * textureLoad(distances, pixel, 0).r;
    let clip = globals.previous_view_projection * vec4f(world_place(behind), 1.0);
    let mirrored = clip.xy / max(clip.w, 1e-6) * vec2f(0.5, -0.5) + 0.5;
    let surface = position.xy * globals.screen.zw - moved;
    let before = mix(mirrored, surface, rough);
    if any(before < vec2f(0.0)) || any(before > vec2f(1.0)) {
        return own;
    }
    let past = textureSampleLevel(last, linear_sampler, before, 0.0);
    if past.a <= 0.0 {
        return own;
    }
    let old = weighted(past.rgb * globals.temporal.x).rgb;
    let clipped = clamp(old, mean - spread, mean + spread);
    let joined = min(mix(LEAST_JOINED, MOST_JOINED, rough), globals.temporal.y + 1.0);
    // On an edge there may be no ray near, and what was there before goes on.
    let result = mix(clipped, weighted(own.rgb).rgb, own.a / joined);
    let scale = 1.0 - max(result.r, max(result.g, result.b));
    return vec4f(min(max(result, vec3f(0.0)) / max(scale, 1e-5), vec3f(65000.0)), 1.0);
}
