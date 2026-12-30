// Light from everywhere on each surface of the picture, by looking around with
// rays: what is near it shades it and lights it, which the probes are too far
// apart to know. One pixel of each square of 2 x 2 follows a ray per picture. The
// average of the last pictures and of the pixels around is what the others get.
// Everything here is exposed light divided by pi.

// The pixel of a square that has the ray changes, so in time all of them do.
fn square_pixel(cell: vec2i) -> vec2i {
    let turn = u32(globals.paths.x) & 3u;
    let offset = vec2u(turn & 1u, (turn ^ (turn >> 1u)) & 1u);
    return min(cell * 2 + vec2i(offset), vec2i(globals.screen.xy) - 1);
}

// Few rays find what is this much brighter than the picture shows, and they would
// leave stains.
const BRIGHTEST = 12.0;
// How much each ray widens per meter.
const DIFFUSE_CONE = 0.1;

@fragment
fn fs_diffuse(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = square_pixel(vec2i(position.xy));
    let depth = textureLoad(depths, pixel, 0);
    if depth == 0.0 {
        return vec4f(0.0);
    }
    let spot = spot_at(pixel, depth);
    let dice = even_dice(vec2u(position.xy), 0u);
    let direction = axes_of(spot.normal) * matte_direction(dice.xy);
    let light = kept_light(seen_light(ray_start(spot), direction, spot.pixel, DIFFUSE_CONE, true, dice.zxy).rgb);
    let most = max(light.r, max(light.g, light.b));
    return vec4f(light * min(1.0, BRIGHTEST / max(most, 1e-6)), 1.0);
}

@group(1) @binding(3) var motion: texture_2d<f32>;
// The light of this picture.
@group(1) @binding(4) var found: texture_2d<f32>;
// What `fs_diffuse_history` made of the last picture.
@group(1) @binding(5) var last_light: texture_2d<f32>;
@group(1) @binding(6) var last_quick: texture_2d<f32>;
@group(1) @binding(7) var last_guide: texture_2d<f32>;

struct Joined {
    // a: how many pictures are in it
    @location(0) light: vec4f,
    // The average of fewer pictures, to notice when the light changes.
    @location(1) quick: vec4f,
    // The surface that has the light. xy: normal, z: meters ahead of the camera
    // or, in the sky, 0
    @location(2) guide: vec4f,
}

const MOST_PICTURES = 128.0;
const QUICK_PICTURES = 8.0;
// How far the average may be from the quick ones around, in standard deviations.
const SPREAD = 2.0;

@fragment
fn fs_diffuse_history(@builtin(position) position: vec4f) -> Joined {
    let cell = vec2i(position.xy);
    let pixel = square_pixel(cell);
    let depth = textureLoad(depths, pixel, 0);
    if depth == 0.0 {
        return Joined(vec4f(0.0), vec4f(0.0), vec4f(0.0));
    }
    let light = textureLoad(found, cell, 0).rgb;
    let packed = textureLoad(normals, pixel, 0).xy;
    let ahead = linear_depth(depth);
    let guide = vec4f(packed, ahead, 1.0);
    let fresh = Joined(vec4f(light, 1.0), vec4f(light, 1.0), guide);
    if globals.jitter.w == 0.0 {
        return fresh;
    }

    // Where the middle of the square was: that of the pixel would move a little in
    // each picture, and blur what stands still.
    let size = vec2f(textureDimensions(last_light));
    let middle = (position.xy * 2.0) * globals.screen.zw;
    let before = middle - textureLoad(motion, pixel, 0).xy;
    let place = before * globals.screen.xy * 0.5 - 0.5;
    let corner = floor(place);
    let part = place - corner;

    let normal = unpack_direction(packed);
    let past = past_of(vec2f(pixel) + 0.5, depth, normal);

    var slow = vec4f(0.0);
    var quick = vec3f(0.0);
    var total = 0.0;
    // First the four squares around the place. Along an edge they may all be of
    // the other surface, whose pixel had the turn: then, any that is close.
    for (var i = 0; i < 4 + 9; i++) {
        if i == 4 && total >= 0.05 {
            break;
        }
        let is_close = i < 4;
        let side = select(vec2i((i - 4) % 3, (i - 4) / 3) - 1, vec2i(i & 1, i >> 1u), is_close);
        let at = select(vec2i(round(place)), vec2i(corner), is_close) + side;
        if any(at < vec2i(0)) || any(at >= vec2i(size)) {
            continue;
        }
        let other = textureLoad(last_guide, at, 0);
        if !is_same_surface(other, normal, past.expected, past.reach) {
            continue;
        }
        let shares = select(1.0 - part, part, side == vec2i(1));
        let share = select(1.0, shares.x * shares.y, is_close);
        slow += textureLoad(last_light, at, 0) * share;
        quick += textureLoad(last_quick, at, 0).rgb * share;
        total += share;
    }
    if total < 0.05 {
        return fresh;
    }
    slow /= total;
    let old = slow.rgb * globals.temporal.x;
    let old_quick = quick / total * globals.temporal.x;
    var count = slow.a + 1.0;
    if globals.temporal.z == 1.0 {
        // Nothing changes in a still picture.
        return Joined(vec4f(mix(old, light, 1.0 / count), count), fresh.quick, guide);
    }
    count = min(count, MOST_PICTURES);

    // The quick ones around, which tell what the light is like now.
    var mean = vec3f(0.0);
    var squares = vec3f(0.0);
    var near_count = 0.0;
    let near = vec2i(round(place));
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let at = clamp(near + vec2i(x, y), vec2i(0), vec2i(size) - 1);
            let other = textureLoad(last_quick, at, 0);
            if other.a > 0.0 {
                let value = other.rgb * globals.temporal.x;
                mean += value;
                squares += value * value;
                near_count += 1.0;
            }
        }
    }
    mean /= max(near_count, 1.0);
    squares /= max(near_count, 1.0);
    let spread = SPREAD * sqrt(max(squares - mean * mean, vec3f(0.0))) + mean * 0.02;
    let clipped = clamp(old, mean - spread, mean + spread);
    // What was far off has to be found again.
    let off = abs(clipped - old) / max(max(old, clipped), vec3f(1e-4));
    count = mix(count, min(count, QUICK_PICTURES), saturate(4.0 * max(off.r, max(off.g, off.b))));

    return Joined(
        vec4f(mix(clipped, light, 1.0 / count), count),
        vec4f(mix(old_quick, light, 1.0 / min(count, QUICK_PICTURES)), 1.0),
        guide,
    );
}

// For the passes that only join pixels.
@group(1) @binding(2) var known_light: texture_2d<f32>;
@group(1) @binding(3) var guides: texture_2d<f32>;

fn ahead_position(pixel: vec2i, ahead: f32) -> vec3f {
    return vec3f(view_plane(vec2f(pixel) + 0.5) * view_scale(ahead), -ahead);
}

// How much what is on another surface matters to one. `normal` is in view space,
// `away` goes from one to the other, and `reach` is how far from the plane of the
// surface the other may be.
fn likeness(normal: vec3f, away: vec3f, reach: f32, other_normal: vec3f) -> f32 {
    let front = saturate(dot(normal, other_normal));
    return saturate(1.0 - abs(dot(away, normal)) / reach) * pow(front, 8.0);
}

// Averages pixels of the same surface, `step` apart. Three of these in a row, each
// with a longer step, reach far with few readings. From Dammertz et al. 2010.
fn spread_light(position: vec2f, step: i32) -> vec4f {
    let cell = vec2i(position);
    let own = textureLoad(known_light, cell, 0);
    let guide = textureLoad(guides, cell, 0);
    if guide.z == 0.0 {
        return vec4f(0.0);
    }
    let normal = (globals.view * vec4f(unpack_direction(guide.xy), 0.0)).xyz;
    let point = ahead_position(square_pixel(cell), guide.z);
    // The longest steps would reach what is in front of the surface.
    let reach = 4.0 * f32(min(step, 4)) * pixel_size(guide.z);
    let end = vec2i(textureDimensions(known_light)) - 1;
    let kernel = array(0.375, 0.25, 0.0625);
    var sum = own.rgb * kernel[0] * kernel[0];
    var total = kernel[0] * kernel[0];
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let at = cell + vec2i(x, y) * step;
            if (x == 0 && y == 0) || any(at < vec2i(0)) || any(at > end) {
                continue;
            }
            let other = textureLoad(guides, at, 0);
            if other.z == 0.0 {
                continue;
            }
            let away = ahead_position(square_pixel(at), other.z) - point;
            let other_normal = (globals.view * vec4f(unpack_direction(other.xy), 0.0)).xyz;
            let weight = kernel[abs(x)] * kernel[abs(y)] * likeness(normal, away, reach, other_normal);
            sum += textureLoad(known_light, at, 0).rgb * weight;
            total += weight;
        }
    }
    return vec4f(sum / total, own.a);
}

// Light of this many pictures starts to have less noise, and of this many has little.
const CALMER_PICTURES = 4.0;
const CALM_PICTURES = 14.0;
// The steps of the second and the third filter for light with a lot of noise. What
// just came into the picture has few rays, and a short reach would leave stains. For
// longer than that, it would take the soft shadows of a room.
const NOISY_STEPS = vec2f(4.0, 14.0);

// How far the noise is from gone, from 1 to 0.
fn noise_left(position: vec2f) -> f32 {
    // The pictures of a still one are joined later, which takes the noise away.
    if globals.temporal.z == 1.0 {
        return 0.0;
    }
    let count = textureLoad(known_light, vec2i(position), 0).a;
    return saturate((CALM_PICTURES - count) / (CALM_PICTURES - CALMER_PICTURES));
}

@fragment
fn fs_spread_1(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return spread_light(position.xy, 1);
}

@fragment
fn fs_spread_2(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return spread_light(position.xy, i32(round(mix(2.0, NOISY_STEPS.x, noise_left(position.xy)))));
}

// With fewer pixels drawn, each covers more of the surface, and the shadow close to
// things would be lost: once the light is calm, the last step is shorter, for about
// the same reach.
@fragment
fn fs_spread_3(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let step = mix(4.0 / globals.detail.y, NOISY_STEPS.y, noise_left(position.xy));
    return spread_light(position.xy, i32(round(step)));
}

// The light of the squares, and what each is of.
@group(1) @binding(3) var square_light: texture_2d<f32>;
@group(1) @binding(4) var square_guides: texture_2d<f32>;
// With fewer pictures than this, the light is still too noisy to be trusted.
const TRUSTED_PICTURES = 4.0;

// The light of every pixel. a: how much to trust it
@fragment
fn fs_diffuse_full(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    let depth = textureLoad(depths, pixel, 0);
    if depth == 0.0 {
        return vec4f(0.0);
    }
    let packed = textureLoad(normals, pixel, 0).xy;
    let normal = (globals.view * vec4f(unpack_direction(packed), 0.0)).xyz;
    let ahead = linear_depth(depth);
    let point = ahead_position(pixel, ahead);
    let reach = 4.0 * pixel_size(ahead);
    let place = position.xy * 0.5 - 0.5;
    let corner = vec2i(floor(place));
    let part = place - floor(place);
    let end = vec2i(textureDimensions(square_light)) - 1;
    var sum = vec4f(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let side = vec2i(i & 1, i >> 1u);
        let at = clamp(corner + side, vec2i(0), end);
        let guide = textureLoad(square_guides, at, 0);
        if guide.z == 0.0 {
            continue;
        }
        let shares = select(1.0 - part, part, side == vec2i(1));
        let away = ahead_position(square_pixel(at), guide.z) - point;
        let other_normal = (globals.view * vec4f(unpack_direction(guide.xy), 0.0)).xyz;
        // Never nothing: something very thin may have no square of its own.
        let weight = shares.x * shares.y * (likeness(normal, away, reach, other_normal) + 1e-3);
        sum += textureLoad(square_light, at, 0) * weight;
        total += weight;
    }
    if total <= 0.0 {
        return vec4f(0.0);
    }
    sum /= total;
    return vec4f(sum.rgb, saturate(sum.a / TRUSTED_PICTURES));
}
