// What surfaces are made of and the light that the sky gives them, for anything
// that lights them.

// The tables of `environment.wgsl`.
@group(0) @binding(4) var sky_table: texture_2d<f32>;
@group(0) @binding(5) var brdf_table: texture_2d<f32>;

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

// What a surface is made of at a point.
struct Paint {
    color: vec3f,
    roughness: f32,
    emissive: vec3f,
    metallic: f32,
    normal: vec3f,
    // Part of the light from around that its own crevices let in.
    open: f32,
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

// Coverage of anti-aliased lines at every whole number. `pixel` is how much a
// pixel covers.
fn grid_lines(position: vec2f, pixel: vec2f, width: f32) -> f32 {
    let distance = abs(fract(position - 0.5) - 0.5);
    let half_width = max(vec2f(width) * 0.5, pixel * 0.5);
    let line = 1.0 - smoothstep(half_width, half_width + pixel, distance);
    // Fades out where lines get closer than a few pixels, avoiding moire.
    let visible = line * (1.0 - smoothstep(vec2f(0.1), vec2f(0.4), pixel));
    return max(visible.x, visible.y);
}
