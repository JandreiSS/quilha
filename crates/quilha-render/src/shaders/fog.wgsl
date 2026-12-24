// Air that glows where light crosses it. Each pixel of a picture of half the
// size walks from the camera to the closest surface and adds the light that
// the air sends back on the way; `fs_blend` puts it over the picture.

@group(1) @binding(0) var linear_sampler: sampler;
@group(1) @binding(1) var depths: texture_depth_2d;

// Places on the way that look for the sun and the lamps, closer together near
// the camera.
const STEPS = 20;
const SPACING = 1.5;
// And for the light from around, which changes little.
const AROUND_STEPS = 2;
// Meters. The air ends here, or the sky could never be seen.
const REACH = 60.0;

// Part of the light that crosses this many meters of air.
fn clear_part(distance: f32) -> f32 {
    return exp(-globals.fog.a * distance);
}

// The pixel of the picture that one of the small picture stands for.
fn full_pixel(small: vec2i) -> vec2i {
    return min(small * 2, vec2i(globals.screen.xy) - 1);
}

// Meters of air in front of what is at a pixel.
fn air_ahead(pixel: vec2f, depth: f32) -> f32 {
    if depth == 0.0 {
        return REACH;
    }
    return min(distance(view_position(pixel, depth), view_start(pixel)), REACH);
}

// Part of the light that turns by an angle with this cosine, for each unit of
// solid angle. From Henyey and Greenstein 1941.
fn turned_part(cosine: f32) -> f32 {
    let g = globals.fog_shape.x;
    let base = 1.0 + g * g - 2.0 * g * cosine;
    return (1.0 - g * g) / (4.0 * PI * base * sqrt(base));
}

// Average light from every side, in the air.
fn light_in_air(world: vec3f) -> vec3f {
    // Two opposite sides, the same distance from all axes, make up for each
    // other.
    let side = vec3f(0.57735);
    // The air faces nowhere. This only has to be larger than zero.
    let facing = vec3f(0.0, 1e-3, 0.0);
    let volume = volume_light(world, facing, facing, side, -side, true);
    return mix(globals.irradiance[0].rgb, (volume.normal + volume.mirrored) * 0.5, volume.part);
}

// `gap` is the distance between places on the way. Closer than that to a lamp,
// the light depends too much on where they are.
fn lamps_in_air(world: vec3f, looking: vec3f, pixel: vec2f, gap: f32) -> vec3f {
    let cluster = cluster_of(world, pixel);
    var sum = vec3f(0.0);
    for (var word = 0u; word < 8u; word++) {
        var bits = clusters[cluster][word];
        while bits != 0u {
            let light = lights[word * 32u + firstTrailingBit(bits)];
            bits &= bits - 1u;
            let offset = light.position - world;
            let strength = lamp_strength(light, offset, 0.25 * gap * gap);
            if strength <= 0.0 {
                continue;
            }
            var arriving = strength * turned_part(-dot(normalize(offset), looking));
            if light.shadow_layer >= 0 {
                arriving *= local_shadow_in_air(light, world);
            }
            sum += light.color * arriving;
        }
    }
    return sum;
}

// Any 4 x 4 pixels start at 16 different parts of a step, which `fs_blend`
// joins. Each picture that is joined moves them by the golden ratio.
fn noise(pixel: vec2u) -> f32 {
    let order = array(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    let index = (pixel.y & 3u) * 4u + (pixel.x & 3u);
    return fract((order[index] + 0.5) / 16.0 + globals.jitter.z * 0.618034);
}

// a: meters of air
@fragment
fn fs_fog(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let full = full_pixel(vec2i(position.xy));
    let pixel = vec2f(full) + 0.5;
    let depth = textureLoad(depths, full, 0);
    let end = air_ahead(pixel, depth);
    let looking = world_direction(view_direction(pixel));
    let start = world_place(view_start(pixel));

    let to_sun = globals.sun_color.rgb * turned_part(dot(looking, globals.to_sun.xyz));
    let begin = noise(vec2u(position.xy));
    var light = vec3f(0.0);
    var last_clear = 1.0;
    var last_part = 0.0;
    for (var i = 0; i < STEPS; i++) {
        let part = pow(f32(i + 1) / f32(STEPS), SPACING);
        let along = mix(last_part, part, begin) * end;
        let world = start + looking * along;
        let clear = clear_part(part * end);
        let arriving = to_sun * sun_shadow_in_air(world)
            + lamps_in_air(world, looking, pixel, (part - last_part) * end);
        light += arriving * (last_clear - clear);
        last_clear = clear;
        last_part = part;
    }
    last_clear = 1.0;
    for (var i = 0; i < AROUND_STEPS; i++) {
        let along = (f32(i) + begin) / f32(AROUND_STEPS) * end;
        let clear = clear_part(f32(i + 1) / f32(AROUND_STEPS) * end);
        light += light_in_air(start + looking * along) * (last_clear - clear);
        last_clear = clear;
    }
    return vec4f(expose(light * globals.fog.rgb), end);
}

// What `fs_fog` found.
@group(1) @binding(2) var fog: texture_2d<f32>;

// Averages 4 x 4 pixels of the small picture, mostly those with as much air as
// this one. a: part of the picture that still shows
@fragment
fn fs_blend(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let end = air_ahead(position.xy, textureLoad(depths, vec2i(position.xy), 0));
    let hidden = 1.0 - clear_part(end);
    let size = vec2f(textureDimensions(fog));
    // Each corner is where four of the 16 meet.
    let first = floor(position.xy * 0.5 - 0.25);
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let uv = (first + 2.0 * vec2f(f32(i & 1u), f32(i >> 1u))) / size;
        let air = textureGather(3, fog, linear_sampler, uv);
        let r = textureGather(0, fog, linear_sampler, uv);
        let g = textureGather(1, fog, linear_sampler, uv);
        let b = textureGather(2, fog, linear_sampler, uv);
        // Those with more or less air count as if they had the same.
        let share = hidden / max(1.0 - exp(-globals.fog.a * air), vec4f(1e-6));
        let near = 1.0 / (0.02 + abs(air - end) / max(end, 1e-3));
        let weight = near * near;
        sum += vec3f(dot(r, share * weight), dot(g, share * weight), dot(b, share * weight));
        total += dot(weight, vec4f(1.0));
    }
    return vec4f(min(sum / total, vec3f(65000.0)), 1.0 - hidden);
}
