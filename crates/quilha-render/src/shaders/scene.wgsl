// Meshes, lit by the sun and the sky.

struct Material {
    base_color: vec4f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
}

// The tables of `environment.wgsl`.
@group(0) @binding(4) var sky_table: texture_2d<f32>;
@group(0) @binding(5) var brdf_table: texture_2d<f32>;
@group(0) @binding(6) var table_sampler: sampler;

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_color_texture: texture_2d<f32>;
@group(1) @binding(2) var base_color_sampler: sampler;
// Roughness in green, metallic in blue.
@group(1) @binding(3) var metallic_roughness_texture: texture_2d<f32>;
@group(1) @binding(4) var metallic_roughness_sampler: sampler;
@group(1) @binding(5) var normal_texture: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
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

// Reads a table whose first and last texels are the ends of each axis.
fn read_table(table: texture_2d<f32>, size: vec2f, position: vec2f) -> vec3f {
    let uv = (position * (size - 1.0) + 0.5) / size;
    return textureSampleLevel(table, table_sampler, uv, 0.0).rgb;
}

// Light of the sky around `direction`, wider the rougher the surface.
fn sky_light(direction: vec3f, roughness: f32) -> vec3f {
    let height = clamp(direction.y, -1.0, 1.0);
    let side = sign(height) * sqrt(abs(height));
    return read_table(sky_table, SKY_TABLE_SIZE, vec2f(side * 0.5 + 0.5, roughness));
}

// Light of half of the sky, divided by pi.
fn sky_irradiance(normal: vec3f) -> vec3f {
    let y = normal.y;
    let light = globals.irradiance[0].rgb
        + globals.irradiance[1].rgb * y
        + globals.irradiance[2].rgb * (1.5 * y * y - 0.5);
    return max(light, vec3f(0.0));
}

// Turns `normal`, which points out of the front of the mesh, by the normal
// texture. Its axes come from how position and UV change across the pixel, so
// meshes do not need tangents.
fn bend_normal(normal: vec3f, world: vec3f, uv: vec2f, texel: vec3f) -> vec3f {
    // 128 is exactly zero, as it is what flat textures contain.
    let bend = (texel * 2.0 - 1.0039216) * vec3f(vec2f(material.normal_scale), 1.0);
    let across_x = cross(dpdy(world), normal);
    let across_y = cross(normal, dpdx(world));
    // Negative when the front of the surface is mirrored or seen from behind.
    let area = dot(dpdx(world), across_x);
    // +U and up in the image, which is towards -V.
    let tangent = across_x * dpdx(uv.x) + across_y * dpdy(uv.x);
    let bitangent = -(across_x * dpdx(uv.y) + across_y * dpdy(uv.y));
    let longest = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if area == 0.0 || longest == 0.0 {
        return normal;
    }
    let side = sign(area) * inverseSqrt(longest);
    return normalize((tangent * bend.x + bitangent * bend.y) * side + normal * bend.z);
}

@fragment
fn fs_main(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let instance = instances[in.instance];
    let base_color = material.base_color * textureSample(base_color_texture, base_color_sampler, in.uv);
    let surface = textureSample(metallic_roughness_texture, metallic_roughness_sampler, in.uv);
    let normal_texel = textureSample(normal_texture, normal_sampler, in.uv).xyz;
    let emissive = instance.emissive.rgb
        + material.emissive * textureSample(emissive_texture, emissive_sampler, in.uv).rgb;

    // Only double-sided materials show their back, where bumps become dents.
    let bent = bend_normal(normalize(in.normal), in.world, in.uv, normal_texel);
    let normal = select(-bent, bent, front);

    // A curve that turns a lot inside a pixel reflects like a rougher surface.
    // Without this, highlights on it would flicker. From Kaplanyan et al. 2016
    // and Tokuyoshi and Kaplanyan 2019.
    let turn_x = dpdx(normal);
    let turn_y = dpdy(normal);
    let turn = min(0.5 * (dot(turn_x, turn_x) + dot(turn_y, turn_y)), 0.18);

    if base_color.a < material.alpha_cutoff {
        discard;
    }

    let metallic = instance.options.y * material.metallic * surface.b;
    let own_roughness = max(instance.color.a * material.roughness * surface.g, MIN_ROUGHNESS);
    let alpha = min(sqrt(pow(own_roughness, 4.0) + turn), 1.0);
    let roughness = sqrt(alpha);
    var color = instance.color.rgb * base_color.rgb;
    let grid = max(grid_lines(in.world.xz, 1.0, 0.015) * 0.35, grid_lines(in.world.xz, 5.0, 0.04) * 0.7);
    color = mix(color, color * 0.25, grid * instance.options.x);

    let offset = globals.camera.xyz - in.world * globals.camera.w;
    let distance = length(offset);
    let to_camera = offset / distance;
    let n_v = clamp(dot(normal, to_camera), MIN_N_V, 1.0);

    // Reflection seen straight on and at a grazing angle. Anything darker than
    // 2% is not a real material but a way to remove the reflection.
    let f0 = mix(vec3f(0.04), color, metallic);
    let f90 = clamp(dot(f0, vec3f(16.5)), 0.0, 1.0);
    let reflected = read_table(brdf_table, BRDF_TABLE_SIZE, vec2f(n_v, roughness)).rg;
    // Rough surfaces bounce light more than once between their microfacets,
    // which the BRDF alone would lose. From Fdez-Aguera 2019.
    let bounces = 1.0 + f0 * (1.0 / (reflected.x + reflected.y) - 1.0);
    let specular = (f0 * reflected.x + f90 * reflected.y) * bounces;
    // Only what is not reflected gets inside the surface.
    let diffuse = color * (1.0 - metallic) * max(1.0 - specular, vec3f(0.0));

    let mirrored = reflect(-to_camera, normal);
    var lit = emissive + diffuse * sky_irradiance(normal) + specular * sky_light(mirrored, roughness);

    let to_sun = globals.to_sun.xyz;
    let n_l = dot(normal, to_sun);
    if n_l > 0.0 {
        let half_vector = normalize(to_sun + to_camera);
        let fresnel = mix(f0, vec3f(f90), fresnel_weight(dot(to_camera, half_vector)));
        let highlight = fresnel * bounces
            * distribution(normal, half_vector, alpha) * visibility(n_l, n_v, alpha);
        lit += (diffuse / PI + highlight) * globals.sun_color.rgb * n_l;
    }

    let haze = (1.0 - exp(-pow(distance / globals.horizon.a, 2.0))) * globals.camera.w;
    return vec4f(expose(mix(lit, globals.horizon.rgb, haze)), 1.0);
}
