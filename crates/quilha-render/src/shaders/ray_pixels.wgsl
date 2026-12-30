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

// Where a surface was in the last picture.
struct Past {
    // Meters ahead of the camera of then.
    expected: f32,
    // How far from there it may have been.
    reach: f32,
}

// Of a place of the picture. `depth` is not that of the sky.
fn past_of(position: vec2f, depth: f32, normal: vec3f) -> Past {
    // Without perspective, the depth of the past is not known, and changes little.
    let w = (globals.previous_view_projection * vec4f(world_place(view_position(position, depth)), 1.0)).w;
    let expected = mix(linear_depth(depth), w, globals.lens.z);
    // On slopes, what is a texel away is much farther.
    let front = max(abs(dot(normal, world_direction(view_direction(position)))), 0.05);
    return Past(expected, expected * 0.02 + 4.0 * pixel_size(expected) / front);
}

// Whether what the last picture had somewhere is of the surface with this normal.
// `guide` has the normal in xy and, in z, the meters ahead of the camera, 0 in the sky.
fn is_same_surface(guide: vec4f, normal: vec3f, expected: f32, reach: f32) -> bool {
    return guide.z != 0.0 && abs(guide.z - expected) <= reach && dot(unpack_direction(guide.xy), normal) >= 0.7;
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
fn matte_light(paint: Paint, place: Place, direction: vec3f, is_near: bool, dice: vec3f) -> vec3f {
    let surface = matte_surface(paint, place, direction);
    return paint.emissive + surface.diffuse * light_at(surface, place, is_near, dice)
        + direct_light(surface, place.position, CLOSEST_LAMP, dice.z);
}

// Light from everywhere at a place, divided by pi. With `is_near`, the volume does
// not know it.
fn light_at(surface: Surface, place: Place, is_near: bool, dice: vec3f) -> vec3f {
    let volume = volume_light(place.position, place.face, surface.to_camera, surface.normal, surface.normal, false);
    if volume.part >= 1.0 && !is_near {
        return volume.normal;
    }
    let beyond = light_beyond(surface, place.position, dice.xy, 0.1, true);
    return select(mix(beyond, volume.normal, volume.part), beyond, is_near);
}

// Smooth things that a mirror shows are mirrors too, up to this roughness.
const MIRROR_ROUGHNESS = 0.5;
// Where their highlights stop getting smaller: too few rays would find them.
const LEAST_ALPHA = 0.04;

// Light from the direction of a ray, and in a the meters to where it comes from.
// `width` is how wide the ray starts, and `cone` how much it widens per meter. One
// that `is_wide` stands for many directions, so what it meets needs no mirrors.
fn seen_light(start: vec3f, direction: vec3f, width: f32, cone: f32, is_wide: bool, dice: vec3f) -> vec4f {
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
    // Probes know nothing about places smaller than the gaps between them, as a
    // shelf: from there, the light is followed once more.
    let is_near = is_wide && hit.distance < max(baked.spacing.x, max(baked.spacing.y, baked.spacing.z));
    let around = light_at(surface, place, is_near, dice);
    var mirrored = around;
    if paint.roughness < MIRROR_ROUGHNESS && !is_wide {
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
    let light = matte_light(paint_at(hit, next), next, turned, false, dice.yzx);
    return mix(light, globals.horizon.rgb, haze_part(hit.distance));
}

// Ready for a texture. What is not a number would never leave a history.
fn kept_light(light: vec3f) -> vec3f {
    let exposed = light * globals.to_sun.w;
    let is_number = exposed.r + exposed.g + exposed.b < 1e30;
    return select(vec3f(0.0), clamp(exposed, vec3f(0.0), vec3f(65000.0)), is_number);
}
