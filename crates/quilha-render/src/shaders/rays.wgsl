// Finds what a ray meets in the whole scene, in view or not.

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

@group(2) @binding(0) var world_rays: acceleration_structure;
@group(2) @binding(1) var<storage, read> ray_vertices: array<RayVertex>;
@group(2) @binding(2) var<storage, read> ray_indices: array<u32>;
@group(2) @binding(3) var<storage, read> ray_draws: array<RayDraw>;
@group(2) @binding(4) var<storage, read> ray_materials: array<RayMaterial>;
// A texture and its sampler have the same place.
@group(2) @binding(6) var ray_textures: binding_array<texture_2d<f32>>;
@group(2) @binding(7) var ray_samplers: binding_array<sampler>;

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

fn corners_at(draw: RayDraw, triangle: u32, at: vec2f) -> Corners {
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
    let uv = vec2f(a.uv[0], a.uv[1]);
    let uv_b = vec2f(b.uv[0], b.uv[1]) - uv;
    let uv_c = vec2f(c.uv[0], c.uv[1]) - uv;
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
}

fn place_at(hit: Hit, direction: vec3f, cone: f32) -> Place {
    let corners = corners_at(ray_draws[hit.draw], hit.triangle, hit.at);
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
    let corners = corners_at(own, triangle, at);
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
