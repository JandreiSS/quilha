// Shadows, read from maps of what each light sees.

const CASCADES: u32 = 4u;
const SUN_MAP_SIZE: f32 = 2048.0;
const LOCAL_MAP_SIZE: f32 = 1024.0;
// The filter reads up to this many texels away.
const FILTER_REACH: f32 = 3.0;
// Surfaces look for their shadow this many texels above themselves, or the
// steps between texels would shade them. The most is at grazing angles; facing
// the light, only rounding has to be beaten.
const NORMAL_OFFSET: f32 = 2.5;
const LEAST_OFFSET: f32 = 0.5;

@group(0) @binding(7) var sun_shadow_maps: texture_depth_2d_array;
@group(0) @binding(8) var local_shadow_maps: texture_depth_2d_array;
@group(0) @binding(9) var shadow_sampler: sampler_comparison;

// Part of the light that arrives, from 0 to 1. `place` is in clip space, after
// the division by w. A tent of 5 x 5 texels in 9 readings, from Castano's
// "Shadow Mapping Summary".
fn read_shadow(maps: texture_depth_2d_array, layer: u32, size: f32, place: vec3f) -> f32 {
    let position = vec2f(place.x * 0.5 + 0.5, 0.5 - place.y * 0.5) * size;
    let corner = floor(position + 0.5);
    let part = position + 0.5 - corner;
    let base = corner - 0.5;
    // Of each pair of texels, the weight and where to read between them.
    let weights = array(4.0 - 3.0 * part, vec2f(7.0), 1.0 + 3.0 * part);
    let offsets = array(
        (3.0 - 2.0 * part) / weights[0] - 2.0,
        (3.0 + part) / weights[1],
        part / weights[2] + 2.0,
    );
    var sum = 0.0;
    for (var y = 0u; y < 3u; y++) {
        for (var x = 0u; x < 3u; x++) {
            let uv = (base + vec2f(offsets[x].x, offsets[y].y)) / size;
            sum += weights[x].x * weights[y].y
                * textureSampleCompareLevel(maps, shadow_sampler, uv, layer, place.z);
        }
    }
    return sum / 144.0;
}

// How far off the surface to look, in texels.
fn shadow_offset(normal: vec3f, to_light: vec3f) -> f32 {
    let n_l = dot(normal, to_light);
    return max(NORMAL_OFFSET * sqrt(max(1.0 - n_l * n_l, 0.0)), LEAST_OFFSET);
}

fn cascade_place(cascade: u32, world: vec3f, offset: vec3f) -> vec3f {
    let point = world + offset * globals.cascade_texels[cascade];
    return (globals.sun_shadows[cascade] * vec4f(point, 1.0)).xyz;
}

// `normal` is the one of the mesh, on the side that is seen.
fn sun_shadow(world: vec3f, normal: vec3f) -> f32 {
    // Fades out at the end of the shadows. The distance is 0 without them.
    let fade = smoothstep(0.9, 1.0, view_depth(world) / max(globals.sun_color.a, 1e-6));
    if fade >= 1.0 {
        return 1.0;
    }
    let offset = normal * shadow_offset(normal, globals.to_sun.xyz);
    for (var cascade = 0u; cascade < CASCADES; cascade++) {
        let place = cascade_place(cascade, world, offset);
        let edge = max(abs(place.x), abs(place.y)) / (1.0 - 2.0 * FILTER_REACH / SUN_MAP_SIZE);
        if edge >= 1.0 {
            continue;
        }
        var light = read_shadow(sun_shadow_maps, cascade, SUN_MAP_SIZE, place);
        // Turns into the next cascade little by little.
        let blend = smoothstep(0.9, 1.0, edge);
        if blend > 0.0 && cascade + 1u < CASCADES {
            let next = cascade_place(cascade + 1u, world, offset);
            light = mix(light, read_shadow(sun_shadow_maps, cascade + 1u, SUN_MAP_SIZE, next), blend);
        }
        return mix(light, 1.0, fade);
    }
    return 1.0;
}

// The same in the air, where a single reading is enough: many are added up.
fn sun_shadow_in_air(world: vec3f) -> f32 {
    let fade = smoothstep(0.9, 1.0, view_depth(world) / max(globals.sun_color.a, 1e-6));
    if fade >= 1.0 {
        return 1.0;
    }
    for (var cascade = 0u; cascade < CASCADES; cascade++) {
        let place = cascade_place(cascade, world, vec3f(0.0));
        if max(abs(place.x), abs(place.y)) < 1.0 - 2.0 / SUN_MAP_SIZE {
            let uv = place.xy * vec2f(0.5, -0.5) + 0.5;
            let light = textureSampleCompareLevel(sun_shadow_maps, shadow_sampler, uv, cascade, place.z);
            return mix(light, 1.0, fade);
        }
    }
    return 1.0;
}

// Which map of a point light covers a direction: +X, -X, +Y, -Y, +Z, -Z.
fn cube_face(direction: vec3f) -> u32 {
    let size = abs(direction);
    if size.x >= size.y && size.x >= size.z {
        return select(0u, 1u, direction.x < 0.0);
    }
    if size.y >= size.z {
        return select(2u, 3u, direction.y < 0.0);
    }
    return select(4u, 5u, direction.z < 0.0);
}

struct LocalPlace {
    // In clip space, after the division by w.
    place: vec3f,
    layer: u32,
    // Only the widest spots go past their map.
    is_covered: bool,
}

fn local_place(light: Light, point: vec3f) -> LocalPlace {
    var layer = u32(light.shadow_layer);
    if light.is_point == 1u {
        layer += cube_face(point - light.position);
    }
    let clip = globals.local_shadows[layer] * vec4f(point, 1.0);
    let place = clip.xyz / clip.w;
    let edge = 1.0 - 2.0 * FILTER_REACH / LOCAL_MAP_SIZE;
    return LocalPlace(place, layer, clip.w > 0.0 && max(abs(place.x), abs(place.y)) < edge);
}

// As `sun_shadow_in_air`.
fn local_shadow_in_air(light: Light, world: vec3f) -> f32 {
    let found = local_place(light, world);
    if !found.is_covered {
        return 1.0;
    }
    let uv = found.place.xy * vec2f(0.5, -0.5) + 0.5;
    return textureSampleCompareLevel(local_shadow_maps, shadow_sampler, uv, found.layer, found.place.z);
}

fn local_shadow(light: Light, world: vec3f, normal: vec3f, to_light: vec3f) -> f32 {
    let from_light = world - light.position;
    let size = abs(from_light);
    let depth = select(
        dot(light.direction, from_light),
        max(size.x, max(size.y, size.z)),
        light.is_point == 1u,
    );
    let offset = shadow_offset(normal, to_light) * light.shadow_texel * depth;
    let found = local_place(light, world + normal * offset);
    if !found.is_covered {
        return 1.0;
    }
    return read_shadow(local_shadow_maps, found.layer, LOCAL_MAP_SIZE, found.place);
}
