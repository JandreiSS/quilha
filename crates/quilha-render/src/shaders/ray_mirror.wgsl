// Shows on surfaces what they reflect, in view or not. Each pixel follows one
// reflection per picture. `fs_blur` of `reflections.wgsl` joins those of the
// pixels around, and this the ones of the pictures before.

// Rougher surfaces do without them: what they reflect is close to the light that
// they get from everywhere. `fs_blur` must know them too.
const FADE_START = 0.5;
const FADE_END = 0.6;

struct Reflection {
    // Exposed. a: how much to trust it
    @location(0) light: vec4f,
    // Meters to what is reflected.
    @location(1) distance: f32,
}

@fragment
fn fs_mirror(@builtin(position) position: vec4f) -> Reflection {
    let pixel = vec2i(position.xy);
    let depth = textureLoad(depths, pixel, 0);
    let roughness = textureLoad(normals, pixel, 0).z;
    if depth == 0.0 || roughness >= FADE_END {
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
    let seen = seen_light(ray_start(spot), direction, spot.pixel, pixel_cone + alpha * 0.25, dice.zxy);
    let trust = 1.0 - smoothstep(FADE_START, FADE_END, roughness);
    return Reflection(vec4f(kept_light(seen.rgb), trust), min(seen.a, 6e4));
}

@group(1) @binding(3) var motion: texture_2d<f32>;
// The reflections of this picture, after the blur, and their distances.
@group(1) @binding(4) var found: texture_2d<f32>;
@group(1) @binding(5) var distances: texture_2d<f32>;
// What this made of the last picture.
@group(1) @binding(6) var last: texture_2d<f32>;

// Pictures that a mirror and a rough surface join.
const LEAST_JOINED = 2.0;
const MOST_JOINED = 24.0;
// The roughness from which on they join the most.
const ROUGH = 0.35;
// How far from what is around a pixel its past may be, in standard deviations.
const SPREAD = 1.5;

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
    if own.a <= 0.0 || depth == 0.0 || globals.jitter.w == 0.0 || globals.temporal.z == 1.0 {
        return own;
    }

    var mean = vec3f(0.0);
    var squares = vec3f(0.0);
    let end = vec2i(globals.screen.xy) - 1;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let near = weighted(textureLoad(found, clamp(pixel + vec2i(x, y), vec2i(0), end), 0).rgb).rgb;
            mean += near / 9.0;
            squares += near * near / 9.0;
        }
    }
    let spread = SPREAD * sqrt(max(squares - mean * mean, vec3f(0.0))) + 1e-3;

    // A mirror shows things that move in the picture as if they were behind it.
    let moved = textureLoad(motion, pixel, 0).xy;
    let along = view_direction(position.xy);
    let behind = view_position(position.xy, depth) + along * textureLoad(distances, pixel, 0).r;
    let clip = globals.previous_view_projection * vec4f(world_place(behind), 1.0);
    let mirrored = clip.xy / max(clip.w, 1e-6) * vec2f(0.5, -0.5) + 0.5;
    let surface = position.xy * globals.screen.zw - moved;
    let before = mix(mirrored, surface, saturate(roughness / ROUGH));
    if any(before < vec2f(0.0)) || any(before > vec2f(1.0)) {
        return own;
    }
    let past = textureSampleLevel(last, linear_sampler, before, 0.0);
    if past.a <= 0.0 {
        return own;
    }
    let old = weighted(past.rgb * globals.temporal.x).rgb;
    let clipped = clamp(old, mean - spread, mean + spread);
    let joined = min(mix(LEAST_JOINED, MOST_JOINED, saturate(roughness / ROUGH)), globals.temporal.y + 1.0);
    let result = mix(clipped, weighted(own.rgb).rgb, 1.0 / joined);
    let scale = 1.0 - max(result.r, max(result.g, result.b));
    return vec4f(min(max(result, vec3f(0.0)) / max(scale, 1e-5), vec3f(65000.0)), own.a);
}
