// Keeps the light of a volume of probes up to date with rays. `baked.wgsl` reads
// it as it does the baked one.
//
// Each round, all the probes look in the same directions, which are one of a few
// fixed sets. What a probe keeps is the average of the last round of each set:
// where nothing changes, nothing flickers, and a change is all in after one round
// of each. The surfaces that a round sees are lit by the one before, so light
// bounces once more every time.

// These must match `probes.rs`.
const SETS: u32 = 8u;
const SET_RAYS: u32 = 512u;

// How narrow the look of each distance is. From Majercik et al. 2019.
const DISTANCE_FOCUS: f32 = 50.0;
// What is farther than this from its direction counts nothing.
const CONE_COS: f32 = 0.8;
const CONE_SIN: f32 = 0.6;
// A probe that sees more of the back of things than this is inside of one.
const MOST_BACKS: f32 = 0.25;
// Distances only matter up to the farthest point a probe lights, and a little
// beyond for the average to be right there. In parts of the distance between
// probes, and in meters, as larger squares do not fit in 16 bits. These two must
// match `bake.rs`.
const REACH: f32 = 1.5;
const MAX_REACH: f32 = 255.0;
// How much each ray widens per meter: together, those of all sets fill the
// sphere.
const CONE: f32 = 0.055;
// Lamps grow no stronger closer than 10 cm, or the few rays that end next to one
// would stand for much more than what is there.
const CLOSEST_LAMP: f32 = 0.01;
// A probe inside of something takes the light from the ones around: from one to
// the side of a surface, for each part of one in front...
const SIDE: f32 = 0.05;
// ...and from one that is also inside.
const HIDDEN: f32 = 1e-3;

struct Round {
    @builtin(position) position: vec4f,
    // The first rounds, which do not have all the sets yet, come before SETS.
    @location(0) @interpolate(flat) number: u32,
}

@vertex
fn vs_round(@builtin(vertex_index) index: u32, @builtin(instance_index) number: u32) -> Round {
    return Round(corner(index), number);
}

fn turned(rotation: vec4f, direction: vec3f) -> vec3f {
    let across = 2.0 * cross(rotation.xyz, direction);
    return direction + rotation.w * across + cross(rotation.xyz, across);
}

// An even spread of directions, turned in another way in each set. From
// Shoemake 1992.
fn set_rotation(batch: u32) -> vec4f {
    let a = (f32(batch) + 0.5) / f32(SETS);
    let b = 2.0 * PI * fract(f32(batch) * 0.7548777);
    let c = 2.0 * PI * fract(f32(batch) * 0.5698403);
    return vec4f(sqrt(1.0 - a) * sin(b), sqrt(1.0 - a) * cos(b), sqrt(a) * sin(c), sqrt(a) * cos(c));
}

fn ray_direction(rotation: vec4f, index: u32) -> vec3f {
    return turned(rotation, even_direction(index));
}

// They go from +Z to -Z, in order.
fn even_direction(index: u32) -> vec3f {
    let z = 1.0 - (2.0 * f32(index) + 1.0) / f32(SET_RAYS);
    let turn = 2.0 * PI * fract(f32(index) * 0.61803399);
    let side = sqrt(1.0 - z * z);
    return vec3f(side * cos(turn), side * sin(turn), z);
}

// Opposite of `turned`.
fn turned_back(rotation: vec4f, direction: vec3f) -> vec3f {
    return turned(vec4f(-rotation.xyz, rotation.w), direction);
}

fn probe_count() -> u32 {
    return baked.counts.x * baked.counts.y * baked.counts.z;
}

fn probe_cell(probe: u32) -> vec3u {
    let counts = baked.counts.xyz;
    return vec3u(probe % counts.x, probe / counts.x % counts.y, probe / (counts.x * counts.y));
}

fn probe_position(probe: u32) -> vec3f {
    let place = (vec3f(probe_cell(probe)) + 0.5) / vec3f(baked.counts.xyz) - 0.5;
    return (baked.volume_to_world * vec4f(place, 1.0)).xyz;
}

// The probe whose square has this pixel.
fn probe_of(position: vec2f, tile: f32) -> u32 {
    let cell = vec2u(position / tile);
    return cell.y * PROBE_COLUMNS + cell.x;
}

// Always the same numbers for the same ray: the light may not flicker.
fn dice(probe: u32, ray: u32, batch: u32) -> f32 {
    var state = (probe * SETS + batch) * SET_RAYS + ray;
    state = state * 747796405u + 2891336453u;
    state = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return f32(((state >> 22u) ^ state) >> 8u) / 16777216.0;
}

// Every surface counts as matte, as in `capture.wgsl`: a probe has too few rays
// for highlights.
fn matte_surface(paint: Paint, place: Place, direction: vec3f) -> Surface {
    let n_v = clamp(-dot(paint.normal, direction), MIN_N_V, 1.0);
    let response = response(paint, n_v);
    let matte = response.diffuse + response.specular;
    let none = vec3f(0.0);
    return Surface(paint.normal, place.face, -direction, n_v, 1.0, none, 0.0, none, matte);
}

// Light of the sky at a surface out of the volume, or of what is in its way.
// Nothing knows what is around it, so this looks.
fn light_beyond(surface: Surface, position: vec3f, random: vec2f) -> vec3f {
    // More often towards the normal, as it matters more there.
    let turn = 2.0 * PI * random.x;
    let z = 1.0 - 2.0 * random.y;
    let side = sqrt(max(1.0 - z * z, 0.0));
    let direction = normalize(surface.normal * 1.001 + vec3f(side * cos(turn), side * sin(turn), z));
    let hit = closest(off_surface(position, surface.own_normal), direction, FARTHEST, CONE);
    if hit.distance < 0.0 {
        return sky_color(direction);
    }
    let place = place_at(hit, direction, CONE);
    let paint = paint_at(hit, place);
    let other = matte_surface(paint, place, direction);
    return paint.emissive + direct_light(other, place.position, CLOSEST_LAMP, random.x);
}

// What each ray finds. a: meters, negative if it is the back of something with
// only one side, which is the inside of something solid. One row per probe.
@fragment
fn fs_rays(in: Round) -> @location(0) vec4f {
    let ray = u32(in.position.x);
    let probe = u32(in.position.y);
    let batch = in.number % SETS;
    let direction = ray_direction(set_rotation(batch), ray);
    let hit = closest(probe_position(probe), direction, FARTHEST, CONE);
    if hit.distance < 0.0 {
        return vec4f(min(sky_color(direction), vec3f(65000.0)), MAX_REACH);
    }
    let place = place_at(hit, direction, CONE);
    let distance = min(hit.distance, MAX_REACH);
    if !place.is_front && (ray_draws[hit.draw].flags & DOUBLE_SIDED) == 0u {
        return vec4f(0.0, 0.0, 0.0, -max(distance, 1e-6));
    }
    let paint = paint_at(hit, place);
    let surface = matte_surface(paint, place, direction);
    let first_dice = dice(probe, ray, batch);
    var volume = volume_light(place.position, place.face, -direction, paint.normal, paint.normal, false);
    if in.number == 0u {
        // There is nothing in the textures yet. Dark, and not lit by the sky,
        // which would shine through walls.
        volume.normal = vec3f(0.0);
    }
    var around = volume.normal * volume.part;
    if volume.part < 1.0 {
        let random = vec2f(first_dice, dice(probe, ray + 7919u, batch));
        around += light_beyond(surface, place.position, random) * (1.0 - volume.part);
    }
    let light = paint.emissive
        + surface.diffuse * around
        + direct_light(surface, place.position, CLOSEST_LAMP, first_dice);
    // What is not a number would stay forever, going from probe to probe.
    let is_fine = light.r + light.g + light.b < 1e9;
    return vec4f(select(vec3f(0.0), clamp(light, vec3f(0.0), vec3f(65000.0)), is_fine), distance);
}

// `fs_rays` of a round.
@group(1) @binding(0) var found: texture_2d<f32>;

// Light of one set of rays by the direction a surface faces, as in `probes.wgsl`.
// a: part of the rays that see the front of things
@fragment
fn fs_set_light(in: Round) -> @location(0) vec4f {
    let probe = probe_of(in.position.xy, IRRADIANCE_TILE);
    if probe >= probe_count() {
        return vec4f(0.0);
    }
    // Turning this instead of all the rays saves time.
    let rotation = set_rotation(in.number % SETS);
    let normal = turned_back(rotation, square_direction(in.position.xy, i32(IRRADIANCE_TILE)));
    var light = vec3f(0.0);
    var total = 0.0;
    var fronts = 0.0;
    for (var ray = 0u; ray < SET_RAYS; ray++) {
        let seen = textureLoad(found, vec2u(ray, probe), 0);
        let weight = max(dot(even_direction(ray), normal), 0.0);
        light += seen.rgb * weight;
        total += weight;
        fronts += select(0.0, 1.0, seen.a >= 0.0);
    }
    return vec4f(light / total, fronts / f32(SET_RAYS));
}

// The same for the mean distance and the mean of its square. b: how much the
// set knows about this direction
@fragment
fn fs_set_distances(in: Round) -> @location(0) vec4f {
    let probe = probe_of(in.position.xy, DISTANCE_TILE);
    if probe >= probe_count() {
        return vec4f(0.0);
    }
    let rotation = set_rotation(in.number % SETS);
    let center = turned_back(rotation, square_direction(in.position.xy, i32(DISTANCE_TILE)));
    let reach = min(REACH * length(baked.spacing.xyz), MAX_REACH);
    var sum = vec2f(0.0);
    var total = 0.0;
    // Only the rays with a height in the cone around the center.
    let height = vec2f(center.z * CONE_COS) + vec2f(1.0, -1.0) * sqrt(max(1.0 - center.z * center.z, 0.0)) * CONE_SIN;
    let highest = select(height.x, 1.0, center.z > CONE_COS);
    let lowest = select(height.y, -1.0, center.z < -CONE_COS);
    let first = u32(max((1.0 - highest) * 0.5 * f32(SET_RAYS) - 1.0, 0.0));
    let last = min(u32((1.0 - lowest) * 0.5 * f32(SET_RAYS) + 1.0), SET_RAYS);
    for (var ray = first; ray < last; ray++) {
        let along = dot(even_direction(ray), center);
        if along <= CONE_COS {
            continue;
        }
        let distance = min(abs(textureLoad(found, vec2u(ray, probe), 0).a), reach);
        let weight = pow(along, DISTANCE_FOCUS);
        sum += vec2f(distance, distance * distance) * weight;
        total += weight;
    }
    return vec4f(sum / max(total, 1e-9), total, 1.0);
}

// The last round of each set, one per layer.
@group(1) @binding(1) var sets: texture_2d_array<f32>;

// How many layers have something.
fn set_count(number: u32) -> u32 {
    return min(number + 1u, SETS);
}

@fragment
fn fs_light(in: Round) -> @location(0) vec4f {
    let cell = vec2u(in.position.xy);
    var sum = vec4f(0.0);
    let count = set_count(in.number);
    for (var batch = 0u; batch < count; batch++) {
        sum += textureLoad(sets, cell, batch, 0);
    }
    let light = sum / f32(count);
    if light.a >= 1.0 - MOST_BACKS {
        return vec4f(light.rgb, 1.0);
    }
    let probe = probe_of(in.position.xy, IRRADIANCE_TILE);
    if probe >= probe_count() || in.number == 0u {
        return vec4f(0.0);
    }
    return vec4f(light_nearby(probe, cell), 0.0);
}

// For a probe inside of something: the light of those right next to it in the
// last round, for places where nothing else is near, as under a cupboard. What
// faces a room is lit by that room, and not by the one on the other side of the
// wall.
fn light_nearby(probe: u32, cell: vec2u) -> vec3f {
    let normal = square_direction(vec2f(cell) + 0.5, i32(IRRADIANCE_TILE));
    let counts = baked.counts.xyz;
    let place = probe_cell(probe);
    let steps = vec3u(1u, counts.x, counts.x * counts.y);
    let texel = cell % u32(IRRADIANCE_TILE);
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var axis = 0u; axis < 3u; axis++) {
        let way = normalize(baked.volume_to_world[axis].xyz);
        for (var side = 0u; side < 2u; side++) {
            if select(place[axis] == 0u, place[axis] + 1u >= counts[axis], side == 1u) {
                continue;
            }
            let other = select(probe - steps[axis], probe + steps[axis], side == 1u);
            let corner = vec2u(other % PROBE_COLUMNS, other / PROBE_COLUMNS) * u32(IRRADIANCE_TILE);
            let light = textureLoad(probe_irradiance, corner + texel, 0);
            let front = max(dot(way, normal) * select(-1.0, 1.0, side == 1u), 0.0);
            let weight = (SIDE + front) * mix(HIDDEN, 1.0, light.a);
            sum += light.rgb * weight;
            total += weight;
        }
    }
    return sum / max(total, 1e-9);
}

@fragment
fn fs_distances(in: Round) -> @location(0) vec4f {
    var sum = vec3f(0.0);
    let count = set_count(in.number);
    for (var batch = 0u; batch < count; batch++) {
        let part = textureLoad(sets, vec2u(in.position.xy), batch, 0);
        sum += vec3f(part.xy, 1.0) * part.z;
    }
    return vec4f(sum.xy / max(sum.z, 1e-9), 0.0, 1.0);
}
