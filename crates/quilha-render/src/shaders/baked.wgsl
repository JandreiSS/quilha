// Light worked out ahead of time: a grid of probes for what comes from every
// side, and pictures taken inside of boxes for reflections.

// These must match `baked.rs` and `light.rs`.
const PROBE_COLUMNS: u32 = 128u;
const IRRADIANCE_TILE: f32 = 8.0;
const DISTANCE_TILE: f32 = 16.0;
const REFLECTION_LODS: f32 = 5.0;
// Lookups move off the surface by these parts of the distance between probes,
// or it would find itself in the way of the light.
const OFF_SURFACE: f32 = 0.2;
const TOWARDS_CAMERA: f32 = 0.1;
// How much the probes inside of walls count. Less would show where they begin.
const INSIDE_WALL: f32 = 0.1;
// Boxes end little by little: the volume in a part of the distance between
// probes, and the reflections in meters.
const VOLUME_EDGE: f32 = 0.1;
const REFLECTION_EDGE: f32 = 0.1;

struct ReflectionBox {
    // To the unit cube centered at the origin.
    world_to_box: mat4x4f,
    // Where the picture was taken.
    position: vec4f,
    // Meters along each axis.
    size: vec4f,
}

struct Baked {
    // To and from the unit cube centered at the origin.
    world_to_volume: mat4x4f,
    volume_to_world: mat4x4f,
    // xyz: probes along each axis, w: 1 if there is a volume
    counts: vec4u,
    // Meters between probes along each axis.
    spacing: vec4f,
    // x: how many boxes
    box_count: vec4u,
    boxes: array<ReflectionBox, 8>,
}

// Also for the tables of `environment.wgsl`.
@group(0) @binding(6) var table_sampler: sampler;
// Light divided by pi, by the direction a surface faces. a: 0 if the probe is
// inside a wall, with the light around it
@group(0) @binding(10) var probe_irradiance: texture_2d<f32>;
// Mean distance to what is in a direction, and the mean of its square.
@group(0) @binding(11) var probe_distances: texture_2d<f32>;
// The rougher the surface, the higher the mip.
@group(0) @binding(12) var reflection_cubes: texture_cube_array<f32>;
@group(0) @binding(13) var<uniform> baked: Baked;

// What the volume says about a point.
struct VolumeLight {
    // On a surface that faces each of the two directions.
    normal: vec3f,
    mirrored: vec3f,
    // Falls from 1 to 0 on the way out of the volume.
    part: f32,
}

// Reads the square of a probe. Its border repeats what is across the edge.
fn read_probe(atlas: texture_2d<f32>, tile: f32, probe: u32, direction: vec3f) -> vec4f {
    let corner = vec2f(vec2u(probe % PROBE_COLUMNS, probe / PROBE_COLUMNS)) * tile;
    let place = (pack_direction(direction) * 0.5 + 0.5) * (tile - 2.0) + 1.0;
    return textureSampleLevel(atlas, table_sampler, (corner + place) / vec2f(textureDimensions(atlas)), 0.0);
}

// From a point in the unit cube of a box of this size to its closest side.
// Negative inside.
fn meters_outside(place: vec3f, size: vec3f) -> f32 {
    let outside = (abs(place) - 0.5) * size;
    return max(outside.x, max(outside.y, outside.z));
}

// How likely it is that nothing is between a probe and a point at `distance`,
// from what the probe sees around its direction. From Donnelly and Lauritzen
// 2006.
fn seen_part(distance: f32, moments: vec2f) -> f32 {
    let beyond = distance - moments.x;
    if beyond <= 0.0 {
        return 1.0;
    }
    let variance = abs(moments.y - moments.x * moments.x);
    let part = variance / (variance + beyond * beyond);
    // The estimate is too high, so light would leak.
    return part * part * part;
}

// Mixes the 8 probes around a point. Those that do not see it count almost
// nothing. From Majercik et al. 2019. `facing` is the normal of the mesh.
// Without `is_mirrored`, that direction is left out.
fn volume_light(
    world: vec3f,
    facing: vec3f,
    to_camera: vec3f,
    normal: vec3f,
    mirrored: vec3f,
    is_mirrored: bool,
) -> VolumeLight {
    var light = VolumeLight(vec3f(0.0), vec3f(0.0), 0.0);
    if baked.counts.w == 0u {
        return light;
    }
    let spacing = baked.spacing.xyz;
    let gap = min(spacing.x, min(spacing.y, spacing.z));
    let point = world + (facing * OFF_SURFACE + to_camera * TOWARDS_CAMERA) * gap;
    let place = (baked.world_to_volume * vec4f(point, 1.0)).xyz;
    let counts = vec3f(baked.counts.xyz);
    // Walls may be on the very edge, and things in front of them may face them:
    // one of the two places is inside.
    let own_place = (baked.world_to_volume * vec4f(world, 1.0)).xyz;
    let size = counts * spacing;
    let outside = min(meters_outside(place, size), meters_outside(own_place, size));
    light.part = 1.0 - saturate(outside / (VOLUME_EDGE * gap));
    if light.part <= 0.0 {
        return light;
    }
    let last = baked.counts.xyz - 1u;
    let cell = clamp((place + 0.5) * counts - 0.5, vec3f(0.0), vec3f(last));
    let first = vec3u(cell);
    let part = fract(cell);
    var total = 0.0;
    for (var corner = 0u; corner < 8u; corner++) {
        let side = vec3u(corner & 1u, (corner >> 1u) & 1u, corner >> 2u);
        let shares = select(1.0 - part, part, side == vec3u(1u));
        let share = shares.x * shares.y * shares.z;
        if share <= 0.0 {
            continue;
        }
        let position = min(first + side, last);
        let probe = (position.z * baked.counts.y + position.y) * baked.counts.x + position.x;
        let center = (vec3f(position) + 0.5) / counts - 0.5;
        let probe_world = (baked.volume_to_world * vec4f(center, 1.0)).xyz;

        // Probes behind the surface get no light that reaches it.
        let to_probe = normalize(probe_world - world + facing * 1e-4);
        let front = dot(to_probe, facing) * 0.5 + 0.5;
        var weight = front * front + 0.2;
        let from_probe = point - probe_world;
        let distance = length(from_probe);
        let moments = read_probe(probe_distances, DISTANCE_TILE, probe, from_probe + vec3f(0.0, 1e-5, 0.0));
        weight *= seen_part(distance, moments.xy);
        // Fades what is almost hidden, and never reaches zero: where every
        // probe is hidden, they count as if none were.
        weight = max(weight, 1e-4);
        weight *= min(weight * weight * 25.0, 1.0);

        let irradiance = read_probe(probe_irradiance, IRRADIANCE_TILE, probe, normal);
        weight = share * mix(INSIDE_WALL, weight, irradiance.a);
        light.normal += irradiance.rgb * weight;
        if is_mirrored {
            light.mirrored += read_probe(probe_irradiance, IRRADIANCE_TILE, probe, mirrored).rgb * weight;
        }
        total += weight;
    }
    if total > 0.0 {
        light.normal /= total;
        light.mirrored /= total;
    }
    return light;
}

// What the pictures of the boxes show in a direction. a: the part of the
// reflection they cover
fn box_light(world: vec3f, direction: vec3f, roughness: f32) -> vec4f {
    var sum = vec4f(0.0);
    for (var index = 0u; index < baked.box_count.x && sum.a < 1.0; index++) {
        let cube = &baked.boxes[index];
        let origin = ((*cube).world_to_box * vec4f(world, 1.0)).xyz;
        let covered = 1.0 - saturate(meters_outside(origin, (*cube).size.xyz) / REFLECTION_EDGE);
        if covered <= 0.0 {
            continue;
        }
        // The walls of the box are where the picture shows them. Looks from its
        // place towards what the reflection hits.
        let ray = ((*cube).world_to_box * vec4f(direction, 0.0)).xyz;
        let side = select(vec3f(-1.0), vec3f(1.0), ray >= vec3f(0.0));
        let steps = (0.5 - origin * side) / max(abs(ray), vec3f(1e-6));
        let hit = world + direction * max(min(steps.x, min(steps.y, steps.z)), 0.0);
        let seen = textureSampleLevel(
            reflection_cubes,
            table_sampler,
            hit - (*cube).position.xyz,
            index,
            roughness * REFLECTION_LODS,
        );
        sum += vec4f(seen.rgb, 1.0) * covered * (1.0 - sum.a);
    }
    return sum;
}
