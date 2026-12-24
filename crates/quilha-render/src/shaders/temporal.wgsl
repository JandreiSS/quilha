// Adds the new picture to the ones before it. Each is drawn a fraction of a
// pixel apart, so together they have smooth edges.

@group(1) @binding(0) var hdr: texture_2d<f32>;
@group(1) @binding(1) var history: texture_2d<f32>;
@group(1) @binding(2) var depth: texture_depth_2d;
@group(1) @binding(3) var motion: texture_2d<f32>;
@group(1) @binding(4) var history_sampler: sampler;

// Part of the new picture in what a window shows, where nothing moves and from
// one pixel per frame on. What stands still needs a steady picture. In what
// moves, a long history would lose detail each time it is read between pixels.
const NEW_PART = 0.06;
const NEW_PART_MOVING = 0.2;
// How far from the colors around a pixel its history may be, in standard
// deviations. Less brings flicker back, more leaves trails.
const SPREAD = 1.25;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    return vec4f(ndc, 0.0, 1.0);
}

// Very bright samples count less, or the edges around them would be jagged:
// the tone curve only comes after the average.
fn sample_weight(color: vec3f) -> f32 {
    return 1.0 / (1.0 + max(color.r, max(color.g, color.b)));
}

// The new picture. A number that is not finite would never leave the history.
fn new_color(pixel: vec2i) -> vec3f {
    return clamp(textureLoad(hdr, pixel, 0).rgb, vec3f(0.0), vec3f(65000.0));
}

// Brightness and two differences of color, which vary less together than red,
// green and blue do. Of colors times their weight, from 0 to 1.
fn to_ycocg(color: vec3f) -> vec3f {
    return vec3f(
        dot(color, vec3f(0.25, 0.5, 0.25)),
        dot(color, vec3f(0.5, 0.0, -0.5)),
        dot(color, vec3f(-0.25, 0.5, -0.25)),
    );
}

fn from_ycocg(color: vec3f) -> vec3f {
    let rest = color.x - color.z;
    return vec3f(rest + color.y, color.x + color.z, rest - color.y);
}

// Of the filter below. A Catmull-Rom filter has 0.5; a little more makes up for
// what is lost by filtering again in every frame. Too much draws halos.
const SHARPNESS = 0.7;

// Reads the history between its pixels, with a cubic filter of 4 x 4 texels
// without its corners, in 5 readings. A plain average would blur the picture a
// little more in each frame of a movement. From Jimenez's "Filmic SMAA".
fn read_history(uv: vec2f, size: vec2f) -> vec3f {
    let position = uv * size;
    let center = floor(position - 0.5) + 0.5;
    let f = position - center;
    let w0 = -SHARPNESS * f * (1.0 - f) * (1.0 - f);
    let w1 = 1.0 + f * f * (SHARPNESS - 3.0 + (2.0 - SHARPNESS) * f);
    let w3 = -SHARPNESS * f * f * (1.0 - f);
    let w2 = 1.0 - w0 - w1 - w3;
    // The two in the middle, read at once between them.
    let w12 = w1 + w2;
    let p0 = (center - 1.0) / size;
    let p12 = (center + w2 / w12) / size;
    let p3 = (center + 2.0) / size;
    let readings = array(
        vec3f(p12.x, p0.y, w12.x * w0.y),
        vec3f(p0.x, p12.y, w0.x * w12.y),
        vec3f(p12.x, p12.y, w12.x * w12.y),
        vec3f(p3.x, p12.y, w3.x * w12.y),
        vec3f(p12.x, p3.y, w12.x * w3.y),
    );
    var sum = vec4f(0.0);
    for (var i = 0u; i < 5u; i++) {
        let reading = readings[i];
        let color = textureSampleLevel(history, history_sampler, reading.xy, 0.0).rgb;
        sum += vec4f(color, 1.0) * reading.z;
    }
    // Some weights are negative, so the result could be too.
    return max(sum.rgb / sum.a, vec3f(0.0));
}

// One more picture of a scene that stands still.
fn add_to_still(color: vec3f, pixel: vec2i) -> vec4f {
    let weight = sample_weight(color);
    let count = globals.temporal.y;
    if count == 0.0 {
        return vec4f(color, weight);
    }
    // The average so far, with the average weight in alpha.
    let average = textureLoad(history, pixel, 0);
    let before = average.a * count;
    let total = before + weight;
    return vec4f((average.rgb * before + color * weight) / total, total / (count + 1.0));
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let color = new_color(pixel);
    if globals.temporal.z == 1.0 {
        return add_to_still(color, pixel);
    }

    let last = vec2i(textureDimensions(hdr)) - 1;
    var closest = pixel;
    var closest_depth = textureLoad(depth, pixel, 0);
    var mean = vec3f(0.0);
    var squares = vec3f(0.0);
    var least = vec3f(1e9);
    var most = vec3f(-1e9);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let near = clamp(pixel + vec2i(x, y), vec2i(0), last);
            let near_depth = textureLoad(depth, near, 0);
            if near_depth > closest_depth {
                closest_depth = near_depth;
                closest = near;
            }
            let near_color = new_color(near);
            let value = to_ycocg(near_color * sample_weight(near_color));
            mean += value / 9.0;
            squares += value * value / 9.0;
            least = min(least, value);
            most = max(most, value);
        }
    }
    let size = vec2f(textureDimensions(hdr));
    // The smooth edge of what moves goes along with it, not with what is behind.
    let moved = textureLoad(motion, closest, 0).xy;
    let before = position.xy / size - moved;
    let count = globals.temporal.y;
    if count == 0.0 || any(before < vec2f(0.0)) || any(before > vec2f(1.0)) {
        return vec4f(color, 1.0);
    }

    // What was hidden, or changed its light, has another color in the history.
    // This brings it back to what the neighbors have now.
    let old = min(read_history(before, size) * globals.temporal.x, vec3f(65000.0));
    let offset = to_ycocg(old * sample_weight(old)) - mean;
    let spread = SPREAD * sqrt(max(squares - mean * mean, vec3f(0.0)));
    // Without the limits of the neighbors, there would be colors none of them has.
    let reach = min(spread, select(mean - least, most - mean, offset > vec3f(0.0))) + 1e-4;
    let excess = abs(offset) / reach;
    let clipped = mean + offset / max(1.0, max(excess.x, max(excess.y, excess.z)));

    // The first pictures after a cut are all worth the same.
    let steady_part = mix(NEW_PART, NEW_PART_MOVING, saturate(length(moved * size)));
    let part = max(steady_part, 1.0 / (count + 1.0));
    let old_weighted = max(from_ycocg(clipped), vec3f(0.0));
    let old_weight = 1.0 - max(old_weighted.r, max(old_weighted.g, old_weighted.b));
    let weight = sample_weight(color);
    let joined = mix(old_weighted, color * weight, part) / mix(max(old_weight, 1e-5), weight, part);
    return vec4f(min(joined, vec3f(65000.0)), 1.0);
}
