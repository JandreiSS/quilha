// Light from the lamps of the scene. The renderer cuts the view into clusters
// and tells which lamps reach each one.

const CLUSTER_GRID: vec3u = vec3u(16u, 9u, 24u);

struct Light {
    position: vec3f,
    range: f32,
    color: vec3f,
    // The first of its shadow maps, or -1 without shadows.
    shadow_layer: i32,
    direction: vec3f,
    // Meters per texel of the shadow map at one meter from the light.
    shadow_texel: f32,
    // The strength at an angle from the axis of a spot is
    // cos(angle) * scale + offset, from 0 to 1.
    cone_scale: f32,
    cone_offset: f32,
    // 1 shines in every direction, with 6 shadow maps.
    is_point: u32,
}

@group(0) @binding(2) var<storage, read> lights: array<Light, 256>;
// One bit per light.
@group(0) @binding(3) var<storage, read> clusters: array<array<u32, 8>, 3456>;

// A point of a surface, ready to receive light.
struct Surface {
    normal: vec3f,
    // The one of the mesh, without its normal texture.
    own_normal: vec3f,
    to_camera: vec3f,
    // Cosine between the two above.
    n_v: f32,
    alpha: f32,
    // Reflection seen straight on and at a grazing angle.
    f0: vec3f,
    f90: f32,
    // Gain from light that bounces between microfacets.
    bounces: vec3f,
    diffuse: vec3f,
}

// Part of the light coming from one direction that goes to the camera.
fn respond(surface: Surface, to_light: vec3f) -> vec3f {
    let n_l = dot(surface.normal, to_light);
    if n_l <= 0.0 {
        return vec3f(0.0);
    }
    let half_vector = normalize(to_light + surface.to_camera);
    let weight = fresnel_weight(dot(surface.to_camera, half_vector));
    let fresnel = mix(surface.f0, vec3f(surface.f90), weight);
    let highlight = fresnel * surface.bounces
        * distribution(surface.normal, half_vector, surface.alpha)
        * visibility(n_l, surface.n_v, surface.alpha);
    return (surface.diffuse / PI + highlight) * n_l;
}

// How strong a light is at the other end of `offset`, which goes from there to
// it. Closer than the square root of `closest`, it grows no more.
fn lamp_strength(light: Light, offset: vec3f, closest: f32) -> f32 {
    let distance2 = dot(offset, offset);
    let reach = distance2 / (light.range * light.range);
    if reach >= 1.0 {
        return 0.0;
    }
    let to_light = offset * inverseSqrt(max(distance2, 1e-12));
    // Falls with the square of the distance, and smoothly to zero at the range.
    let window = 1.0 - reach * reach;
    let cone = smoothstep(0.0, 1.0, -dot(light.direction, to_light) * light.cone_scale + light.cone_offset);
    return window * window * cone / max(distance2, closest);
}

fn light_from(light: Light, surface: Surface, world: vec3f) -> vec3f {
    let offset = light.position - world;
    let strength = lamp_strength(light, offset, 1e-4);
    if strength <= 0.0 {
        return vec3f(0.0);
    }
    let to_light = offset * inverseSqrt(max(dot(offset, offset), 1e-12));
    var arriving = strength * respond(surface, to_light);
    if light.shadow_layer >= 0 && any(arriving > vec3f(0.0)) {
        arriving *= local_shadow(light, world, surface.own_normal, to_light);
    }
    return light.color * arriving;
}

// `pixel` is the position in the picture.
fn cluster_of(world: vec3f, pixel: vec2f) -> u32 {
    let depth = max(view_depth(world), 1e-6);
    let slice = log2(depth) * globals.clusters.z + globals.clusters.w;
    let cell = vec3u(clamp(vec3f(pixel * globals.clusters.xy, slice), vec3f(0.0), vec3f(CLUSTER_GRID - 1u)));
    return (cell.z * CLUSTER_GRID.y + cell.y) * CLUSTER_GRID.x + cell.x;
}

fn lamp_light(surface: Surface, world: vec3f, pixel: vec2f) -> vec3f {
    let cluster = cluster_of(world, pixel);
    var sum = vec3f(0.0);
    for (var word = 0u; word < 8u; word++) {
        var bits = clusters[cluster][word];
        while bits != 0u {
            let index = word * 32u + firstTrailingBit(bits);
            bits &= bits - 1u;
            sum += light_from(lights[index], surface, world);
        }
    }
    return sum;
}
