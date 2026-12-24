// How surfaces reflect: GGX microfacets with Smith shadowing. `alpha` is the
// roughness squared.

const PI: f32 = 3.14159265;
// Below this, 16-bit numbers and single samples cannot follow the highlight.
const MIN_ROUGHNESS: f32 = 0.045;

// Views flatter than this divide by almost zero.
const MIN_N_V: f32 = 0.001;
// Sizes of the tables of `environment.wgsl`.
const BRDF_TABLE_SIZE: vec2f = vec2f(128.0, 128.0);
const SKY_TABLE_SIZE: vec2f = vec2f(256.0, 32.0);

// Share of microfacets that face the half vector.
fn distribution(normal: vec3f, half_vector: vec3f, alpha: f32) -> f32 {
    // The cross product keeps the precision that 1 - cos^2 loses near zero.
    let across = cross(normal, half_vector);
    let along = dot(normal, half_vector) * alpha;
    let k = alpha / (dot(across, across) + along * along);
    return k * k / PI;
}

// Microfacets visible to both the light and the camera, already divided by
// 4 * n_l * n_v.
fn visibility(n_l: f32, n_v: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let light = n_l * sqrt(n_v * n_v * (1.0 - a2) + a2);
    let view = n_v * sqrt(n_l * n_l * (1.0 - a2) + a2);
    return 0.5 / (light + view);
}

// How far Schlick's Fresnel is from f0 to f90.
fn fresnel_weight(v_h: f32) -> f32 {
    return pow(1.0 - clamp(v_h, 0.0, 1.0), 5.0);
}

// Microfacet around +Z, more likely where `distribution` is larger. Each index
// up to `count` gives a different one.
fn sample_microfacet(index: u32, count: u32, alpha: f32) -> vec3f {
    let turn = 2.0 * PI * (f32(index) + 0.5) / f32(count);
    let random = f32(reverseBits(index)) * 2.3283064e-10;
    let cos2 = (1.0 - random) / (1.0 + (alpha * alpha - 1.0) * random);
    let sine = sqrt(max(1.0 - cos2, 0.0));
    return vec3f(sine * cos(turn), sine * sin(turn), sqrt(cos2));
}
