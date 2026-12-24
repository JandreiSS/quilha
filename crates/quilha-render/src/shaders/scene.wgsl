// Meshes, lit by the sun, the lamps and what is around them: the baked light
// or the sky. `prepass.wgsl` draws them
// first: only what it left closest to the camera is lit.

// The tables of `environment.wgsl`.
@group(0) @binding(4) var sky_table: texture_2d<f32>;
@group(0) @binding(5) var brdf_table: texture_2d<f32>;

// What `occlusion.wgsl` found, or a single white texel.
@group(2) @binding(0) var occlusion: texture_2d<f32>;
// The same of `reflections.wgsl`, or a single clear texel.
@group(2) @binding(1) var reflections: texture_2d<f32>;

struct Varyings {
    // Both passes must find exactly the same depth.
    @builtin(position) @invariant position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) @interpolate(flat) instance: u32,
    @location(3) uv: vec2f,
    // `world` in the previous frame
    @location(4) previous: vec3f,
}

@vertex
fn vs_main(
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @builtin(instance_index) index: u32,
    @builtin(vertex_index) vertex: u32,
) -> Varyings {
    let skin = instances[index].skin;
    var place = vec4f(position, 1.0);
    var previous = place;
    var facing = vec4f(normal, 0.0);
    if skin.x != 0u {
        let bent = bend(skin, skin.y, vertex);
        place = bent * place;
        previous = bend(skin, skin.z, vertex) * previous;
        facing = bent * facing;
    }
    let world = instances[index].model * place;
    var out: Varyings;
    out.position = globals.view_projection * world;
    out.world = world.xyz;
    out.normal = (instances[index].normal * facing).xyz;
    out.instance = index;
    out.uv = uv;
    out.previous = (instances[index].previous * previous).xyz;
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
    let bent = (tangent * bend.x + bitangent * bend.y) * side + normal * bend.z;
    // A gray texel, by mistake or as an average, has no direction.
    if dot(bent, bent) < 1e-4 {
        return normal;
    }
    return normalize(bent);
}

// The normal on the side that is seen, with the normal texture.
fn seen_normal(in: Varyings, front: bool) -> vec3f {
    let texel = sample(normal_texture, normal_sampler, in.uv).xyz;
    // Only double-sided materials show their back, where bumps become dents.
    let bent = bend_normal(normalize(in.normal), in.world, in.uv, texel);
    return select(-bent, bent, front);
}

// `own` multiplies the material.
fn seen_roughness(own: f32, normal: vec3f) -> f32 {
    // A curve that turns a lot inside a pixel reflects like a rougher surface.
    // Without this, highlights on it would flicker. From Kaplanyan et al. 2016
    // and Tokuyoshi and Kaplanyan 2019.
    let turn_x = dpdx(normal);
    let turn_y = dpdy(normal);
    let turn = min(0.5 * (dot(turn_x, turn_x) + dot(turn_y, turn_y)), 0.18);
    let roughness = max(own * material.roughness, MIN_ROUGHNESS);
    return sqrt(min(sqrt(pow(roughness, 4.0) + turn), 1.0));
}

struct AroundLight {
    // On a matte surface, divided by pi.
    normal: vec3f,
    // In a reflection.
    mirrored: vec3f,
}

// Light that is not from the sun or the lamps. Inside the baked volume, that of
// the sky never counts: it would shine through walls. `facing` is the normal of
// the mesh.
fn light_around(world: vec3f, facing: vec3f, to_camera: vec3f, normal: vec3f, roughness: f32) -> AroundLight {
    let direction = reflect(-to_camera, normal);
    let seen = box_light(world, direction, roughness);
    let volume = volume_light(world, facing, to_camera, normal, direction, seen.a < 1.0);
    let beyond = mix(sky_light(direction, roughness), volume.mirrored, volume.part);
    return AroundLight(
        mix(sky_irradiance(normal), volume.normal, volume.part),
        seen.rgb + beyond * (1.0 - seen.a),
    );
}

// Part of the light from around that reaches a pixel.
fn open_part(position: vec2f) -> f32 {
    let last = textureDimensions(occlusion) - 1;
    return textureLoad(occlusion, min(vec2u(position), last), 0).r;
}

// What the rest of the picture shows in the reflection of a pixel, before the
// exposure. a: how much of it is known
fn picture_light(position: vec2f) -> vec4f {
    let last = textureDimensions(reflections) - 1;
    let found = textureLoad(reflections, min(vec2u(position), last), 0);
    return vec4f(found.rgb / globals.to_sun.w, found.a);
}

// Close surfaces also bounce light, the more the brighter they are. This takes
// them for the same color as this one. From Jimenez et al. 2016.
fn bounced_part(open: f32, color: vec3f) -> vec3f {
    let a = 2.0404 * color - 0.3324;
    let b = 4.7951 * color - 0.6417;
    let c = 2.7552 * color + 0.6903;
    return max(vec3f(open), ((open * a - b) * open + c) * open);
}

// Of a reflection, which comes from fewer directions the smoother the surface.
// From Lagarde and de Rousiers 2014.
fn reflected_part(open: f32, n_v: f32, roughness: f32) -> f32 {
    return saturate(pow(n_v + open, exp2(-16.0 * roughness - 1.0)) - 1.0 + open);
}

// What a surface is made of at a pixel.
struct Paint {
    color: vec3f,
    roughness: f32,
    emissive: vec3f,
    metallic: f32,
    normal: vec3f,
}

// Leaves out the pixels in the holes of the material.
fn painted(in: Varyings, front: bool) -> Paint {
    let instance = instances[in.instance];
    let base_color = material.base_color * sample(base_color_texture, base_color_sampler, in.uv);
    let surface = sample(metallic_roughness_texture, metallic_roughness_sampler, in.uv);
    let emissive = instance.emissive.rgb
        + material.emissive * sample(emissive_texture, emissive_sampler, in.uv).rgb;

    let normal = seen_normal(in, front);
    let roughness = seen_roughness(instance.color.a * surface.g, normal);

    if base_color.a < material.alpha_cutoff {
        discard;
    }

    let metallic = instance.options.y * material.metallic * surface.b;
    var color = instance.color.rgb * base_color.rgb;
    let grid = max(grid_lines(in.world.xz, 1.0, 0.015) * 0.35, grid_lines(in.world.xz, 5.0, 0.04) * 0.7);
    color = mix(color, color * 0.25, grid * instance.options.x);
    return Paint(color, roughness, emissive, metallic, normal);
}

// What a surface does with light, seen at an angle.
struct Response {
    // Reflection seen straight on and at a grazing angle.
    f0: vec3f,
    f90: f32,
    // Gain from light that bounces between microfacets.
    bounces: vec3f,
    // Part of an even light that is reflected, and that comes out after going
    // inside.
    specular: vec3f,
    diffuse: vec3f,
}

fn response(paint: Paint, n_v: f32) -> Response {
    // Reflection seen straight on and at a grazing angle. Anything darker than
    // 2% is not a real material but a way to remove the reflection.
    let f0 = mix(vec3f(0.04), paint.color, paint.metallic);
    let f90 = clamp(dot(f0, vec3f(16.5)), 0.0, 1.0);
    let reflected = read_table(brdf_table, BRDF_TABLE_SIZE, vec2f(n_v, paint.roughness)).rg;
    // Rough surfaces bounce light more than once between their microfacets,
    // which the BRDF alone would lose. From Fdez-Aguera 2019.
    let bounces = 1.0 + f0 * (1.0 / (reflected.x + reflected.y) - 1.0);
    let specular = (f0 * reflected.x + f90 * reflected.y) * bounces;
    // Only what is not reflected gets inside the surface.
    let diffuse = paint.color * (1.0 - paint.metallic) * max(1.0 - specular, vec3f(0.0));
    return Response(f0, f90, bounces, specular, diffuse);
}

@fragment
fn fs_main(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let paint = painted(in, front);
    let normal = paint.normal;
    let roughness = paint.roughness;
    let offset = globals.camera.xyz - in.world * globals.camera.w;
    let distance = length(offset);
    let to_camera = offset / distance;
    let n_v = clamp(dot(normal, to_camera), MIN_N_V, 1.0);
    let response = response(paint, n_v);

    let mesh_normal = normalize(in.normal);
    let own_normal = select(-mesh_normal, mesh_normal, front);
    let around = light_around(in.world, own_normal, to_camera, normal, roughness);
    let open = open_part(in.position.xy);
    // The picture knows by itself what is in the way of its light.
    let seen = picture_light(in.position.xy);
    let mirrored = mix(around.mirrored * reflected_part(open, n_v, roughness), seen.rgb, seen.a);
    var lit = paint.emissive
        + response.diffuse * around.normal * bounced_part(open, paint.color)
        + response.specular * mirrored;

    let point = Surface(
        normal,
        own_normal,
        to_camera,
        n_v,
        roughness * roughness,
        response.f0,
        response.f90,
        response.bounces,
        response.diffuse,
    );
    let sun = globals.sun_color.rgb * respond(point, globals.to_sun.xyz);
    if any(sun > vec3f(0.0)) {
        lit += sun * sun_shadow(in.world, own_normal);
    }
    lit += lamp_light(point, in.world, in.position.xy);

    let haze = (1.0 - exp(-pow(distance / globals.horizon.a, 2.0))) * globals.camera.w;
    return vec4f(expose(mix(lit, globals.horizon.rgb, haze)), 1.0);
}
