// Turns the HDR picture into display colors.

@group(1) @binding(0) var linear_sampler: sampler;
@group(1) @binding(1) var hdr: texture_2d<f32>;
// Light to spread, smaller than the picture.
@group(1) @binding(2) var bloom: texture_2d<f32>;

// AgX by Troy Sobotka, with Benjamin Wrensch's fit of its curve. Very bright
// colors fade to white without changing hue: strong lamps keep their color,
// and gold does not turn yellow. A little contrast and saturation make up for
// its flat look.
const CONTRAST = 1.2;
const SATURATION = 1.15;
const TO_AGX = mat3x3f(
    vec3f(0.842479062, 0.042328224, 0.042375655),
    vec3f(0.078433600, 0.878468636, 0.078433600),
    vec3f(0.079223745, 0.079166127, 0.879142974),
);
const FROM_AGX = mat3x3f(
    vec3f(1.196879005, -0.052896852, -0.052971636),
    vec3f(-0.098020881, 1.151903130, -0.098043450),
    vec3f(-0.099029744, -0.098961177, 1.151073673),
);
// Range of the curve, in stops around 1.
const DARKEST = -12.47393;
const BRIGHTEST = 4.026069;
const GAMMA = 2.2;

// The result is encoded with `GAMMA`.
fn tonemap(color: vec3f) -> vec3f {
    let stops = log2(max(TO_AGX * color, vec3f(1e-10)));
    let x = saturate((stops - DARKEST) / (BRIGHTEST - DARKEST));
    let x2 = x * x;
    let x4 = x2 * x2;
    let curve = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2
        + 0.1191 * x - 0.00232;
    let contrasted = pow(max(curve, vec3f(0.0)), vec3f(CONTRAST));
    let luminance = dot(contrasted, vec3f(0.2126, 0.7152, 0.0722));
    return saturate(FROM_AGX * mix(vec3f(luminance), contrasted, SATURATION));
}

// Noise between -0.5 and 0.5 that spreads evenly over neighboring pixels, by
// Jorge Jimenez.
fn dither(position: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(position, vec2f(0.06711056, 0.00583715)))) - 0.5;
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let sharp = textureLoad(hdr, vec2i(position.xy), 0).rgb;
    let uv = position.xy / vec2f(textureDimensions(hdr));
    let spread = textureSampleLevel(bloom, linear_sampler, uv, 0.0).rgb;
    let color = tonemap(mix(sharp, spread, globals.temporal.w));
    // Up to half a step of an 8-bit screen, which hides bands in smooth skies.
    let encoded = color + dither(position.xy) / 255.0;
    return vec4f(pow(saturate(encoded), vec3f(GAMMA)), 1.0);
}
