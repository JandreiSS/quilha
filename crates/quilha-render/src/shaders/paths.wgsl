// Follows light as far as it goes, for the pictures that the faster ways are
// measured against. The average of many paths is right: nothing is left out,
// smoothed or cut. Joined to `rays.wgsl`.

// Longer ones do not exist, but few get here: see `KEPT_BOUNCES`.
const MOST_BOUNCES = 64;
// After this many, darker paths end by chance, and the ones that go on stand for
// them.
const KEPT_BOUNCES = 4;
// As in `light_from`.
const CLOSEST_TO_LAMP: f32 = 1e-4;

var<private> dice_state: u32;

// `path` tells apart those of a pixel.
fn start_dice(pixel: vec2u, path: u32) {
    dice_state = pixel.x + pixel.y * 16384u;
    roll_state();
    dice_state ^= path * 2654435769u;
    roll_state();
}

// From O'Neill 2014.
fn roll_state() -> u32 {
    let state = dice_state;
    dice_state = state * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// From 0 to 1, without 1.
fn roll() -> f32 {
    return f32(roll_state() >> 8u) / 16777216.0;
}

fn roll2() -> vec2f {
    let first = roll();
    return vec2f(first, roll());
}

// A surface that a path met, with what the choice of the next direction needs.
struct Stop {
    surface: Surface,
    position: vec3f,
    // Part of the light that leaves as a reflection.
    specular: vec3f,
}

fn stop_at(paint: Paint, face: vec3f, position: vec3f, to_camera: vec3f) -> Stop {
    let n_v = clamp(dot(paint.normal, to_camera), MIN_N_V, 1.0);
    let response = response(paint, n_v);
    return Stop(
        Surface(
            paint.normal,
            face,
            to_camera,
            n_v,
            paint.roughness * paint.roughness,
            response.f0,
            response.f90,
            response.bounces,
            response.diffuse,
        ),
        position,
        response.specular,
    );
}

// A direction that light may come from, and how much of it goes on to the
// camera, already divided by how likely the direction was.
struct Turn {
    direction: vec3f,
    part: vec3f,
}

fn turn_at(stop: Stop) -> Turn {
    let surface = stop.surface;
    let axes = axes_of(surface.normal);
    let sums = vec2f(dot(stop.specular, vec3f(1.0)), dot(surface.diffuse, vec3f(1.0)));
    // Bumps may face away from the camera. No microfacet reflects there.
    let is_seen = dot(surface.normal, surface.to_camera) > MIN_N_V;
    var mirrored = 0.0;
    if is_seen {
        mirrored = select(clamp(sums.x / max(sums.x + sums.y, 1e-9), 0.1, 0.9), 1.0, sums.y <= 0.0);
    }
    let own = roll();
    let random = roll2();
    var direction: vec3f;
    if own < mirrored {
        let facet = axes * seen_microfacet(surface.to_camera * axes, surface.alpha, random);
        direction = reflect(-surface.to_camera, facet);
    } else {
        direction = axes * matte_direction(random);
    }
    let n_l = dot(surface.normal, direction);
    // Bumps do not let light through the mesh.
    if n_l <= 0.0 || dot(surface.own_normal, direction) <= 0.0 {
        return Turn(direction, vec3f(0.0));
    }
    let half_vector = normalize(direction + surface.to_camera);
    let a2 = surface.alpha * surface.alpha;
    let n_v = surface.n_v;
    let facets = distribution(surface.normal, half_vector, surface.alpha)
        / (2.0 * (n_v + sqrt(a2 + (1.0 - a2) * n_v * n_v)));
    // Both ways could have led here.
    let chance = mix(n_l / PI, facets, mirrored);
    return Turn(direction, respond(surface, direction) / chance);
}

// The back of what has only one side, which is the inside of something solid.
fn is_inside(hit: Hit, place: Place) -> bool {
    return !place.is_front && (ray_draws[hit.draw].flags & DOUBLE_SIDED) == 0u;
}

// Light that arrives at a point from a direction, by one of the paths it may
// take.
fn arriving_light(origin: vec3f, first_direction: vec3f) -> vec3f {
    var start = origin;
    var direction = first_direction;
    var kept = vec3f(1.0);
    var sum = vec3f(0.0);
    for (var bounce = 0; bounce < MOST_BOUNCES; bounce++) {
        let hit = closest(start, direction, FARTHEST, 0.0);
        if hit.distance < 0.0 {
            return sum + kept * sky_color(direction);
        }
        let place = place_at(hit, direction, 0.0);
        if is_inside(hit, place) {
            return sum;
        }
        let haze = haze_part(hit.distance);
        sum += kept * globals.horizon.rgb * haze;
        kept *= 1.0 - haze;
        let paint = detailed_paint_at(hit, place);
        let stop = stop_at(paint, place.face, place.position, -direction);
        sum += kept * (paint.emissive + direct_light(stop.surface, place.position, CLOSEST_TO_LAMP, roll()));
        let turn = turn_at(stop);
        kept *= turn.part;
        let most = max(kept.r, max(kept.g, kept.b));
        // Also for what is not a number.
        if !(most > 0.0) {
            return sum;
        }
        if bounce >= KEPT_BOUNCES && most < 1.0 {
            if roll() >= most {
                return sum;
            }
            kept /= most;
        }
        start = off_surface(place.position, place.face);
        direction = turn.direction;
    }
    return sum;
}

// All the light that a surface sends to the camera, but its own.
fn followed_light(stop: Stop) -> vec3f {
    let direct = direct_light(stop.surface, stop.position, CLOSEST_TO_LAMP, roll());
    let turn = turn_at(stop);
    if !any(turn.part > vec3f(0.0)) {
        return direct;
    }
    let start = off_surface(stop.position, stop.surface.own_normal);
    return direct + turn.part * arriving_light(start, turn.direction);
}

// What is not a number would spoil the whole average.
fn only_numbers(light: vec3f) -> vec3f {
    let is_number = light.r + light.g + light.b < 1e30;
    return select(vec3f(0.0), light, is_number);
}
