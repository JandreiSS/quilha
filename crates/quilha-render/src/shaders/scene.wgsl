// Basic lighting for M1: sun, sky ambient and a simple highlight.
// PBR, HDR and shadows replace this in M4.

struct Globals {
    view_projection: mat4x4f,
    // Clip space to directions from the camera, without its position.
    sky_directions: mat4x4f,
    // w = 1: camera position. w = 0: direction to an orthographic camera.
    camera: vec4f,
    to_sun: vec4f,
    sun_color: vec4f,
    zenith: vec4f,
    // rgb: color, a: haze distance
    horizon: vec4f,
    ground: vec4f,
}

struct Instance {
    model: mat4x4f,
    normal: mat4x4f,
    // rgb: color, a: roughness. Both multiply the material.
    color: vec4f,
    // x: 1 to draw the grid
    options: vec4f,
}

struct Material {
    base_color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<storage, read> instances: array<Instance>;

// Bindings 3 to 6 hold the metallic-roughness and normal textures, for M4.
@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_color_texture: texture_2d<f32>;
@group(1) @binding(2) var base_color_sampler: sampler;
@group(1) @binding(7) var emissive_texture: texture_2d<f32>;
@group(1) @binding(8) var emissive_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) @interpolate(flat) instance: u32,
    @location(3) uv: vec2f,
}

@vertex
fn vs_main(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @builtin(instance_index) index: u32,
) -> Varyings {
    let world = instances[index].model * vec4f(position, 1.0);
    var out: Varyings;
    out.position = globals.view_projection * world;
    out.world = world.xyz;
    out.normal = (instances[index].normal * vec4f(normal, 0.0)).xyz;
    out.instance = index;
    out.uv = uv;
    return out;
}

fn sky_color(direction: vec3f) -> vec3f {
    if direction.y < 0.0 {
        return mix(globals.horizon.rgb, globals.ground.rgb, smoothstep(0.0, 0.3, -direction.y));
    }
    return mix(globals.horizon.rgb, globals.zenith.rgb, sqrt(direction.y));
}

// Coverage of anti-aliased lines at every multiple of `spacing`.
fn grid_lines(point: vec2f, spacing: f32, width: f32) -> f32 {
    let position = point / spacing;
    let pixel = fwidth(position);
    let distance = abs(fract(position - 0.5) - 0.5);
    let half_width = max(vec2f(width / spacing) * 0.5, pixel * 0.5);
    let line = 1.0 - smoothstep(half_width, half_width + pixel, distance);
    // Fades out where lines get closer than a few pixels, avoiding moire.
    let visible = line * (1.0 - smoothstep(vec2f(0.1), vec2f(0.4), pixel));
    return max(visible.x, visible.y);
}

fn tonemap(color: vec3f) -> vec3f {
    // Narkowicz's fit of the ACES curve.
    let mapped = color * (2.51 * color + 0.03) / (color * (2.43 * color + 0.59) + 0.14);
    return clamp(mapped, vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_main(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let base_color = material.base_color * textureSample(base_color_texture, base_color_sampler, in.uv);
    let emissive = material.emissive * textureSample(emissive_texture, emissive_sampler, in.uv).rgb;
    if base_color.a < material.alpha_cutoff {
        discard;
    }

    let instance = instances[in.instance];
    let roughness = instance.color.a * material.roughness;
    var albedo = instance.color.rgb * base_color.rgb;
    let grid = max(grid_lines(in.world.xz, 1.0, 0.015) * 0.35, grid_lines(in.world.xz, 5.0, 0.04) * 0.7);
    albedo = mix(albedo, albedo * 0.25, grid * instance.options.x);

    // Only double-sided materials show their back.
    let normal = normalize(select(-in.normal, in.normal, front));
    let offset = globals.camera.xyz - in.world * globals.camera.w;
    let distance = length(offset);
    let to_camera = offset / distance;
    let half_vector = normalize(globals.to_sun.xyz + to_camera);

    let sun = max(dot(normal, globals.to_sun.xyz), 0.0);
    let shininess = mix(256.0, 4.0, sqrt(roughness));
    let highlight = pow(max(dot(normal, half_vector), 0.0), shininess) * (1.0 - roughness) * 0.6;
    let ambient = mix(globals.ground.rgb, (globals.zenith.rgb + globals.horizon.rgb) * 0.4, normal.y * 0.5 + 0.5);
    let lit = albedo * (ambient + globals.sun_color.rgb * sun / 3.14159)
        + globals.sun_color.rgb * highlight * sun
        + emissive;

    let haze = (1.0 - exp(-pow(distance / globals.horizon.a, 2.0))) * globals.camera.w;
    return vec4f(tonemap(mix(lit, globals.horizon.rgb, haze)), 1.0);
}

struct SkyVaryings {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyVaryings {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    // Depth 0 is infinitely far: the sky only fills what nothing covered.
    return SkyVaryings(vec4f(ndc, 0.0, 1.0), ndc);
}

@fragment
fn fs_sky(in: SkyVaryings) -> @location(0) vec4f {
    let near = globals.sky_directions * vec4f(in.ndc, 1.0, 1.0);
    let direction = normalize(near.xyz / near.w);
    let glow = pow(max(dot(direction, globals.to_sun.xyz), 0.0), 800.0);
    return vec4f(tonemap(sky_color(direction) + globals.sun_color.rgb * glow), 1.0);
}
