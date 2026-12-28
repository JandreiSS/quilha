// What the rays that leave the surfaces of the picture share: where they start
// and the light that they bring. Joined to `rays.wgsl` and `view.wgsl`.

@group(1) @binding(0) var linear_sampler: sampler;
@group(1) @binding(1) var depths: texture_depth_2d;
@group(1) @binding(2) var normals: texture_2d<f32>;

// The surface in a pixel of the picture, in the world.
struct Spot {
    position: vec3f,
    normal: vec3f,
    to_camera: vec3f,
    roughness: f32,
    // Meters from one pixel to the next.
    pixel: f32,
}

// `depth` is not that of the sky.
fn spot_at(pixel: vec2i, depth: f32) -> Spot {
    let position = vec2f(pixel) + 0.5;
    let packed = textureLoad(normals, pixel, 0);
    return Spot(
        world_place(view_position(position, depth)),
        unpack_direction(packed.xy),
        -world_direction(view_direction(position)),
        packed.z,
        pixel_size(linear_depth(depth)),
    );
}

// The depth is not exact, so rays start a part of a pixel off the surface.
fn ray_start(spot: Spot) -> vec3f {
    return off_surface(spot.position, spot.normal) + (spot.normal + spot.to_camera) * spot.pixel * 0.1;
}

// The place of a pixel along a curve that fills squares of 64 x 64 of them. What
// is close along it is also close in the picture. By David Hilbert.
fn place_along_curve(pixel: vec2u) -> u32 {
    var at = pixel & vec2u(63u);
    var index = 0u;
    for (var side = 32u; side > 0u; side /= 2u) {
        let part = select(vec2u(0u), vec2u(1u), (at & vec2u(side)) != vec2u(0u));
        index += side * side * ((3u * part.x) ^ part.y);
        if part.y == 0u {
            if part.x == 1u {
                at = vec2u(63u) - at;
            }
            at = at.yx;
        }
    }
    return index;
}

// Numbers from 0 to 1 that cover all evenly, both over the pixels around and over
// the pictures one after the other. The sequence is from Roberts 2018, and its use
// from Jimenez et al. 2016. `other` tells apart the uses of a pixel.
fn even_dice(pixel: vec2u, other: u32) -> vec3f {
    // Each picture goes on where the pixels around do not repeat it.
    let index = place_along_curve(pixel) + 288u * u32(globals.paths.x);
    // Whole numbers overflow back to the start and stay exact.
    let turned = vec3u(index) * vec3u(3518319155u, 2882110345u, 2360945575u)
        + other * vec3u(2654435769u, 1640531527u, 3337565984u);
    return vec3f(turned >> vec3u(8u)) / 16777216.0;
}

// Light that something met by a ray sends back, if all of it is matte.
fn matte_light(paint: Paint, place: Place, direction: vec3f, dice: vec3f) -> vec3f {
    let surface = matte_surface(paint, place, direction);
    return paint.emissive + surface.diffuse * light_at(surface, place, dice)
        + direct_light(surface, place.position, CLOSEST_LAMP, dice.z);
}

// Light from everywhere at a place, divided by pi.
fn light_at(surface: Surface, place: Place, dice: vec3f) -> vec3f {
    let volume = volume_light(place.position, place.face, surface.to_camera, surface.normal, surface.normal, false);
    if volume.part >= 1.0 {
        return volume.normal;
    }
    return mix(light_beyond(surface, place.position, dice.xy, 0.1), volume.normal, volume.part);
}

// Smooth things that a mirror shows are mirrors too, up to this roughness.
const MIRROR_ROUGHNESS = 0.5;
// Where their highlights stop getting smaller: too few rays would find them.
const LEAST_ALPHA = 0.04;

// Light from the direction of a ray, and in a the meters to where it comes from.
// `width` is how wide the ray starts, and `cone` how much it widens per meter.
fn seen_light(start: vec3f, direction: vec3f, width: f32, cone: f32, dice: vec3f) -> vec4f {
    let hit = closest(start, direction, FARTHEST, cone);
    if hit.distance < 0.0 {
        return vec4f(sky_color(direction), FARTHEST);
    }
    let place = place_at(hit, direction, cone + width / max(hit.distance, 1e-3));
    if is_inside(hit, place) {
        return vec4f(0.0, 0.0, 0.0, hit.distance);
    }
    let paint = detailed_paint_at(hit, place);
    let n_v = clamp(-dot(paint.normal, direction), MIN_N_V, 1.0);
    let response = response(paint, n_v);
    let surface = Surface(
        paint.normal,
        place.face,
        -direction,
        n_v,
        max(paint.roughness * paint.roughness, LEAST_ALPHA),
        response.f0,
        response.f90,
        response.bounces,
        response.diffuse,
    );
    let around = light_at(surface, place, dice);
    var mirrored = around;
    if paint.roughness < MIRROR_ROUGHNESS {
        mirrored = mirrored_light(place, paint, direction, dice);
    }
    let light = paint.emissive + surface.diffuse * around + response.specular * mirrored
        + direct_light(surface, place.position, CLOSEST_LAMP, dice.z);
    return vec4f(mix(light, globals.horizon.rgb, haze_part(hit.distance)), hit.distance);
}

// One more reflection, where everything counts as matte.
fn mirrored_light(place: Place, paint: Paint, direction: vec3f, dice: vec3f) -> vec3f {
    var turned = reflect(direction, paint.normal);
    if dot(turned, place.face) <= 0.0 {
        turned = reflect(direction, place.face);
    }
    let cone = 0.02 + paint.roughness * paint.roughness;
    let hit = closest(off_surface(place.position, place.face), turned, FARTHEST, cone);
    if hit.distance < 0.0 {
        return sky_light(turned, paint.roughness);
    }
    let next = place_at(hit, turned, cone);
    if is_inside(hit, next) {
        return vec3f(0.0);
    }
    let light = matte_light(paint_at(hit, next), next, turned, dice.yzx);
    return mix(light, globals.horizon.rgb, haze_part(hit.distance));
}

// Ready for a texture. What is not a number would never leave a history.
fn kept_light(light: vec3f) -> vec3f {
    let exposed = light * globals.to_sun.w;
    let is_number = exposed.r + exposed.g + exposed.b < 1e30;
    return select(vec3f(0.0), clamp(exposed, vec3f(0.0), vec3f(65000.0)), is_number);
}
