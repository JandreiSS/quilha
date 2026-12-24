// Meshes. Basic lighting: sun, sky ambient and a simple highlight. PBR and
// shadows replace this later in M4.

struct Material {
    base_color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
}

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
    return vec4f(expose(mix(lit, globals.horizon.rgb, haze)), 1.0);
}
