// Fills the two tables that light surfaces from the whole sky at once. The
// first and last texels are the ends of each axis; `scene.wgsl` reads them the
// same way.

const SAMPLES: u32 = 1024u;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4f(ndc, 0.0, 1.0);
}

// Part of a white sky a surface reflects, by the cosine of the view angle (x)
// and roughness (y). Red multiplies f0 and green multiplies f90.
@fragment
fn fs_brdf(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let cell = floor(position.xy) / (BRDF_TABLE_SIZE - 1.0);
    let n_v = max(cell.x, MIN_N_V);
    let alpha = pow(max(cell.y, MIN_ROUGHNESS), 2.0);
    let view = vec3f(sqrt(1.0 - n_v * n_v), 0.0, n_v);
    var sum = vec2f(0.0);
    for (var i = 0u; i < SAMPLES; i++) {
        let facet = sample_microfacet(i, SAMPLES, alpha);
        let v_h = dot(view, facet);
        let n_l = 2.0 * v_h * facet.z - n_v;
        if n_l > 0.0 && v_h > 0.0 {
            let weight = visibility(n_l, n_v, alpha) * 4.0 * n_l * v_h / facet.z;
            let fresnel = fresnel_weight(v_h);
            sum += vec2f(1.0 - fresnel, fresnel) * weight;
        }
    }
    return vec4f(sum / f32(SAMPLES), 0.0, 1.0);
}

// Sky seen in a reflection, by the height of its direction (x) and roughness
// (y). The sky has no sides, so the height is enough. The sun is left out: it
// lights surfaces by itself.
@fragment
fn fs_sky_light(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let cell = floor(position.xy) / (SKY_TABLE_SIZE - 1.0);
    // Heights are closer together at the horizon, where the sky changes most.
    let side = cell.x * 2.0 - 1.0;
    let height = side * abs(side);
    let level = sqrt(max(1.0 - height * height, 0.0));
    let alpha = cell.y * cell.y;
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = 0u; i < SAMPLES; i++) {
        // The surface faces the reflection itself, along +Z.
        let facet = sample_microfacet(i, SAMPLES, alpha);
        let light = 2.0 * facet.z * facet - vec3f(0.0, 0.0, 1.0);
        if light.z > 0.0 {
            sum += sky_color(vec3f(0.0, light.z * height + light.x * level, 0.0)) * light.z;
            total += light.z;
        }
    }
    return vec4f(min(sum / total, vec3f(65000.0)), 1.0);
}
