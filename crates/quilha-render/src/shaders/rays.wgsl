// Finds what a ray meets in the whole scene, in view or not, and the light of the
// sun and the lamps there.

struct RayVertex {
    position: array<f32, 3>,
    normal: array<f32, 3>,
    uv: array<f32, 2>,
}

// One for each of `instances`.
struct RayDraw {
    first_index: u32,
    // Of the bent copy, for a mesh with a pose.
    first_vertex: u32,
    material: u32,
    flags: u32,
}

const HAS_HOLES = 1u;
const DOUBLE_SIDED = 2u;

struct RayMaterial {
    base_color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
    // Color, roughness and metallic, normal, and emissive.
    textures: vec4u,
}

const NO_TEXTURE = 0xffffffffu;

// The lamps of the whole scene. Those with shadows have a layer of 0.
struct RayLamps {
    // x: how many
    count: vec4u,
    all: array<Light>,
}

@group(2) @binding(0) var world_rays: acceleration_structure;
@group(2) @binding(1) var<storage, read> ray_vertices: array<RayVertex>;
@group(2) @binding(2) var<storage, read> ray_indices: array<u32>;
@group(2) @binding(3) var<storage, read> ray_draws: array<RayDraw>;
@group(2) @binding(4) var<storage, read> ray_materials: array<RayMaterial>;
@group(2) @binding(5) var<storage, read> ray_lamps: RayLamps;
// A texture and its sampler have the same place.
@group(2) @binding(6) var ray_textures: binding_array<texture_2d<f32>>;
@group(2) @binding(7) var ray_samplers: binding_array<sampler>;

// Meters. Nothing is farther.
const FARTHEST = 1e5;

// The closest thing on the way of a ray.
struct Hit {
    // Negative if there is nothing.
    distance: f32,
    draw: u32,
    triangle: u32,
    // How close to the second and the third corners.
    at: vec2f,
}

// A place on a triangle, in the space of its mesh.
struct Corners {
    position: vec3f,
    // As the vertices tell.
    normal: vec3f,
    // Of the triangle, towards its front. Twice as long as its area.
    face: vec3f,
    uv: vec2f,
    // How much of the texture fits in twice that area.
    uv_area: f32,
}

// As `surface_uv` leaves them in the picture.
fn corner_uv(draw: u32, corner: RayVertex) -> vec2f {
    let normal = vec3f(corner.normal[0], corner.normal[1], corner.normal[2]);
    return surface_uv(instances[draw].tiling, normal, vec2f(corner.uv[0], corner.uv[1]));
}

fn corners_at(index: u32, triangle: u32, at: vec2f) -> Corners {
    let draw = ray_draws[index];
    let first = draw.first_index + triangle * 3u;
    let a = ray_vertices[draw.first_vertex + ray_indices[first]];
    let b = ray_vertices[draw.first_vertex + ray_indices[first + 1u]];
    let c = ray_vertices[draw.first_vertex + ray_indices[first + 2u]];
    let position = vec3f(a.position[0], a.position[1], a.position[2]);
    let to_b = vec3f(b.position[0], b.position[1], b.position[2]) - position;
    let to_c = vec3f(c.position[0], c.position[1], c.position[2]) - position;
    let normal = vec3f(a.normal[0], a.normal[1], a.normal[2]) * (1.0 - at.x - at.y)
        + vec3f(b.normal[0], b.normal[1], b.normal[2]) * at.x
        + vec3f(c.normal[0], c.normal[1], c.normal[2]) * at.y;
    let uv = corner_uv(index, a);
    let uv_b = corner_uv(index, b) - uv;
    let uv_c = corner_uv(index, c) - uv;
    return Corners(
        position + to_b * at.x + to_c * at.y,
        normal,
        cross(to_b, to_c),
        uv + uv_b * at.x + uv_c * at.y,
        abs(uv_b.x * uv_c.y - uv_b.y * uv_c.x),
    );
}

// How much of a texture, along one side of it, a ray of this `width` in meters
// covers where it meets a triangle. `face` is `Corners.face` in the world.
fn covered_part(corners: Corners, face: vec3f, direction: vec3f, width: f32) -> f32 {
    let area = max(length(face), 1e-20);
    // Longer on slopes, but mips blur both ways: a middle ground.
    let slope = sqrt(max(abs(dot(face, direction)) / area, 0.05));
    return sqrt(corners.uv_area / area) * width / slope;
}

// White without the texture.
fn read_ray_texture(index: u32, uv: vec2f, covered: f32) -> vec4f {
    if index == NO_TEXTURE {
        return vec4f(1.0);
    }
    let size = vec2f(textureDimensions(ray_textures[index]));
    let lod = log2(max(covered * max(size.x, size.y), 1e-6));
    return textureSampleLevel(ray_textures[index], ray_samplers[index], uv, max(lod, 0.0));
}

fn face_in_world(draw: u32, face: vec3f) -> vec3f {
    // The columns of the cofactors of the transform, which take areas along.
    let model = instances[draw].model;
    let x = model[0].xyz;
    let y = model[1].xyz;
    let z = model[2].xyz;
    let side = select(1.0, -1.0, dot(cross(x, y), z) < 0.0);
    return (cross(y, z) * face.x + cross(z, x) * face.y + cross(x, y) * face.z) * side;
}

// Where a ray meets something, in the world.
struct Place {
    position: vec3f,
    // As the vertices tell, on the side that is seen.
    normal: vec3f,
    // Of the triangle, on the side that is seen.
    face: vec3f,
    // What the ray sees is the outside of the mesh.
    is_front: bool,
    uv: vec2f,
    // Part of a side of a texture that the ray covers.
    covered: f32,
    // Meters across the ray.
    width: f32,
}

fn place_at(hit: Hit, direction: vec3f, cone: f32) -> Place {
    let corners = corners_at(hit.draw, hit.triangle, hit.at);
    let instance = &instances[hit.draw];
    let face = face_in_world(hit.draw, corners.face);
    // From the corners, as the GPU knows nothing about the front of mirrored
    // meshes.
    let is_front = dot(face, direction) < 0.0;
    let side = select(-1.0, 1.0, is_front);
    let normal = ((*instance).normal * vec4f(corners.normal, 0.0)).xyz;
    return Place(
        ((*instance).model * vec4f(corners.position, 1.0)).xyz,
        normalize(normal) * side,
        normalize(face) * side,
        is_front,
        corners.uv,
        covered_part(corners, face, direction, cone * hit.distance),
        cone * hit.distance,
    );
}

// Where rays that leave a surface start: a little off it, or they would meet
// it. `face` is the side they leave to. Farther from the origin, numbers are
// less exact.
fn off_surface(position: vec3f, face: vec3f) -> vec3f {
    let size = abs(position);
    return position + face * (2e-4 + 1e-5 * max(size.x, max(size.y, size.z)));
}

// Whether a triangle with holes has something at a place.
fn is_solid(draw: u32, triangle: u32, at: vec2f, direction: vec3f, width: f32) -> bool {
    let own = ray_draws[draw];
    let material = &ray_materials[own.material];
    let corners = corners_at(draw, triangle, at);
    let covered = covered_part(corners, face_in_world(draw, corners.face), direction, width);
    let alpha = (*material).base_color.a * read_ray_texture((*material).textures.x, corners.uv, covered).a;
    return alpha >= (*material).alpha_cutoff;
}

// `direction` has a length of 1. `cone` is how much the ray widens per meter.
fn closest(origin: vec3f, direction: vec3f, reach: f32, cone: f32) -> Hit {
    var query: ray_query;
    rayQueryInitialize(&query, world_rays, RayDesc(RAY_FLAG_NONE, 0xffu, 0.0, reach, origin, direction));
    while rayQueryProceed(&query) {
        // Only triangles that may have holes stop here.
        let found = rayQueryGetCandidateIntersection(&query);
        if is_solid(found.instance_custom_data, found.primitive_index, found.barycentrics, direction, cone * found.t) {
            rayQueryConfirmIntersection(&query);
        }
    }
    let found = rayQueryGetCommittedIntersection(&query);
    if found.kind == RAY_QUERY_INTERSECTION_NONE {
        return Hit(-1.0, 0u, 0u, vec2f(0.0));
    }
    return Hit(found.t, found.instance_custom_data, found.primitive_index, found.barycentrics);
}

// Whether anything is on the way. Both sides of everything count, as in shadow
// maps.
fn is_blocked(origin: vec3f, direction: vec3f, reach: f32) -> bool {
    var query: ray_query;
    rayQueryInitialize(&query, world_rays, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, 0xffu, 0.0, reach, origin, direction));
    while rayQueryProceed(&query) {
        let found = rayQueryGetCandidateIntersection(&query);
        if is_solid(found.instance_custom_data, found.primitive_index, found.barycentrics, direction, 0.0) {
            rayQueryConfirmIntersection(&query);
        }
    }
    return rayQueryGetCommittedIntersection(&query).kind != RAY_QUERY_INTERSECTION_NONE;
}

// What the thing at a place is made of, without its grid and bumps, which are
// smaller than what most rays look for.
fn paint_at(hit: Hit, place: Place) -> Paint {
    let instance = &instances[hit.draw];
    let material = &ray_materials[ray_draws[hit.draw].material];
    let textures = (*material).textures;
    let color = (*material).base_color.rgb * read_ray_texture(textures.x, place.uv, place.covered).rgb;
    let surface = read_ray_texture(textures.y, place.uv, place.covered);
    let emissive = (*material).emissive * read_ray_texture(textures.w, place.uv, place.covered).rgb;
    return Paint(
        (*instance).color.rgb * color,
        max((*instance).color.a * (*material).roughness * surface.g, MIN_ROUGHNESS),
        (*instance).emissive.rgb + emissive,
        (*instance).options.y * (*material).metallic * surface.b,
        place.normal,
        1.0,
    );
}

// `paint_at` with everything that a camera would see.
fn detailed_paint_at(hit: Hit, place: Place) -> Paint {
    var paint = paint_at(hit, place);
    let own = ray_draws[hit.draw];
    let instance = &instances[hit.draw];
    let material = &ray_materials[own.material];

    let strength = (*instance).options.x;
    if strength > 0.0 {
        let point = place.position.xz;
        // Lines need some width to be smooth.
        let seen = vec2f(max(place.width, 1e-3));
        let grid = max(
            grid_lines(point, seen, 0.015) * 0.35,
            grid_lines(point / 5.0, seen / 5.0, 0.04 / 5.0) * 0.7,
        );
        paint.color = mix(paint.color, paint.color * 0.25, grid * strength);
    }

    let bumps = (*material).textures.z;
    if bumps == NO_TEXTURE {
        return paint;
    }
    let texel = read_ray_texture(bumps, place.uv, place.covered).xyz;
    // As `bend_normal` of `scene.wgsl`, with sides of the triangle instead of
    // pixels.
    let first = own.first_index + hit.triangle * 3u;
    let a = ray_vertices[own.first_vertex + ray_indices[first]];
    let b = ray_vertices[own.first_vertex + ray_indices[first + 1u]];
    let c = ray_vertices[own.first_vertex + ray_indices[first + 2u]];
    let position = vec3f(a.position[0], a.position[1], a.position[2]);
    let to_b = vec3f(b.position[0], b.position[1], b.position[2]) - position;
    let to_c = vec3f(c.position[0], c.position[1], c.position[2]) - position;
    let x = ((*instance).model * vec4f(to_b, 0.0)).xyz;
    let y = ((*instance).model * vec4f(to_c, 0.0)).xyz;
    let uv = corner_uv(hit.draw, a);
    let uv_b = corner_uv(hit.draw, b) - uv;
    let uv_c = corner_uv(hit.draw, c) - uv;
    let side = select(-1.0, 1.0, place.is_front);
    let normal = place.normal * side;
    let across_x = cross(y, normal);
    let across_y = cross(normal, x);
    let area = dot(x, across_x);
    let tangent = across_x * uv_b.x + across_y * uv_c.x;
    let bitangent = -(across_x * uv_b.y + across_y * uv_c.y);
    let longest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if area == 0.0 || longest == 0.0 {
        return paint;
    }
    let bend = (texel * 2.0 - 1.0039216) * vec3f(vec2f((*material).normal_scale), 1.0);
    let bent = (tangent * bend.x + bitangent * bend.y) * (sign(area) * inverseSqrt(longest)) + normal * bend.z;
    if dot(bent, bent) >= 1e-4 {
        paint.normal = normalize(bent) * side;
    }
    return paint;
}

// Lamps that get a ray of their own at each place. With more of them in reach,
// this many are picked, the brightest more often.
const MOST_LAMPS = 4u;
// Shadows start this far from a lamp, or closer in small ranges. Must match
// `shadows.rs`.
const NEAREST_CASTER = vec2f(1e-3, 0.01);

// Without shadows.
fn lamp_at(index: u32, surface: Surface, position: vec3f, closest: f32) -> vec3f {
    let light = ray_lamps.all[index];
    let offset = light.position - position;
    let strength = lamp_strength(light, offset, closest);
    if strength <= 0.0 {
        return vec3f(0.0);
    }
    let to_light = offset * inverseSqrt(max(dot(offset, offset), 1e-12));
    return light.color * strength * respond(surface, to_light);
}

// `dice`, from 0 to 1, picks lamps. For `closest`, see `lamp_strength`.
fn lamps_at(surface: Surface, position: vec3f, closest: f32, dice: f32) -> vec3f {
    var count = 0u;
    var total = 0.0;
    for (var index = 0u; index < ray_lamps.count.x; index++) {
        let arriving = lamp_at(index, surface, position, closest);
        let weight = arriving.r + arriving.g + arriving.b;
        if weight > 0.0 {
            count++;
            total += weight;
        }
    }
    var sum = vec3f(0.0);
    if count == 0u {
        return sum;
    }
    let start = off_surface(position, surface.own_normal);
    // Picks are evenly spaced along the sum of all.
    let step = total / f32(MOST_LAMPS);
    var passed = 0.0;
    for (var index = 0u; index < ray_lamps.count.x; index++) {
        let arriving = lamp_at(index, surface, position, closest);
        let weight = arriving.r + arriving.g + arriving.b;
        if weight <= 0.0 {
            continue;
        }
        var share = 1.0;
        if count > MOST_LAMPS {
            let picks = ceil((passed + weight) / step - dice) - ceil(passed / step - dice);
            passed += weight;
            if picks <= 0.0 {
                continue;
            }
            share = picks * step / weight;
        }
        let light = &ray_lamps.all[index];
        if (*light).shadow_layer >= 0 {
            let offset = (*light).position - start;
            let distance = length(offset);
            let reach = distance - min((*light).range * NEAREST_CASTER.x, NEAREST_CASTER.y);
            if reach > 0.0 && is_blocked(start, offset / distance, reach) {
                continue;
            }
        }
        sum += arriving * share;
    }
    return sum;
}

// Light of the sun and the lamps that a surface sends to where it is seen from.
fn direct_light(surface: Surface, position: vec3f, closest: f32, dice: f32) -> vec3f {
    var light = lamps_at(surface, position, closest, dice);
    let to_sun = globals.to_sun.xyz;
    let sun = globals.sun_color.rgb * respond(surface, to_sun);
    if any(sun > vec3f(0.0)) {
        // The scene turns the shadows of the sun off.
        let has_shadows = globals.sun_color.a > 0.0;
        if !has_shadows || !is_blocked(off_surface(position, surface.own_normal), to_sun, FARTHEST) {
            light += sun;
        }
    }
    return light;
}

// Part of the light from a distance that the haze takes the place of.
fn haze_part(distance: f32) -> f32 {
    return 1.0 - exp(-pow(distance / globals.horizon.a, 2.0));
}

// Axes across a direction, and the direction. From Duff et al. 2017.
fn axes_of(normal: vec3f) -> mat3x3f {
    let side = select(-1.0, 1.0, normal.z >= 0.0);
    let a = -1.0 / (side + normal.z);
    let b = normal.x * normal.y * a;
    return mat3x3f(
        vec3f(1.0 + side * normal.x * normal.x * a, side * b, -side * normal.x),
        vec3f(b, side + normal.y * normal.y * a, -normal.y),
        normal,
    );
}

// Any direction as likely as any other, from two numbers from 0 to 1.
fn any_direction(random: vec2f) -> vec3f {
    let turn = 2.0 * PI * random.x;
    let z = 1.0 - 2.0 * random.y;
    let side = sqrt(max(1.0 - z * z, 0.0));
    return vec3f(side * cos(turn), side * sin(turn), z);
}

// Around +Z, more often towards it, as light matters to a matte surface.
fn matte_direction(random: vec2f) -> vec3f {
    let turn = 2.0 * PI * random.x;
    let side = sqrt(random.y);
    return vec3f(side * cos(turn), side * sin(turn), sqrt(1.0 - random.y));
}

// One of the microfacets around +Z that `to_camera` sees, as often as it sees
// them. From Dupuy and Benyoub 2023.
fn seen_microfacet(to_camera: vec3f, alpha: f32, random: vec2f) -> vec3f {
    let stretched = normalize(vec3f(to_camera.xy * alpha, to_camera.z));
    let turn = 2.0 * PI * random.x;
    let z = (1.0 - random.y) * (1.0 + stretched.z) - stretched.z;
    let side = sqrt(max(1.0 - z * z, 0.0));
    let half_vector = vec3f(side * cos(turn), side * sin(turn), z) + stretched;
    return normalize(vec3f(half_vector.xy * alpha, max(half_vector.z, 1e-6)));
}

// The back of what has only one side, which is the inside of something solid.
fn is_inside(hit: Hit, place: Place) -> bool {
    return !place.is_front && (ray_draws[hit.draw].flags & DOUBLE_SIDED) == 0u;
}

// Lamps grow no stronger closer than 10 cm, or the few rays that end next to one
// would stand for much more than what is there.
const CLOSEST_LAMP: f32 = 0.01;

// For rays that stand for many: every surface counts as matte, as in
// `capture.wgsl`. They are too few for highlights.
fn matte_surface(paint: Paint, place: Place, direction: vec3f) -> Surface {
    let n_v = clamp(-dot(paint.normal, direction), MIN_N_V, 1.0);
    let response = response(paint, n_v);
    let matte = response.diffuse + response.specular;
    let none = vec3f(0.0);
    return Surface(paint.normal, place.face, -direction, n_v, 1.0, none, 0.0, none, matte);
}

// Light of the sky at a surface out of the volume, or of what is in its way.
// Nothing knows what is around it, so this looks. `cone` is as in `closest`, and
// `has_probes` tells whether to count what the volume knows there.
fn light_beyond(surface: Surface, position: vec3f, random: vec2f, cone: f32, has_probes: bool) -> vec3f {
    // More often towards the normal, as it matters more there.
    let direction = normalize(surface.normal * 1.001 + any_direction(random));
    let hit = closest(off_surface(position, surface.own_normal), direction, FARTHEST, cone);
    if hit.distance < 0.0 {
        return sky_color(direction);
    }
    let place = place_at(hit, direction, cone);
    if is_inside(hit, place) {
        return vec3f(0.0);
    }
    let paint = paint_at(hit, place);
    let other = matte_surface(paint, place, direction);
    var light = paint.emissive + direct_light(other, place.position, CLOSEST_LAMP, random.x);
    if has_probes {
        let volume = volume_light(place.position, place.face, -direction, paint.normal, paint.normal, false);
        light += other.diffuse * volume.normal * volume.part;
    }
    return light;
}
