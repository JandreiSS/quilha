// Shows on smooth surfaces what is elsewhere in the picture. Each pixel follows
// one of its reflections through the depth of the picture until something is in the
// way, and takes the color that place had in the last picture. Where nothing
// is found, `scene.wgsl` uses the light from around.

@group(1) @binding(0) var linear_sampler: sampler;
@group(1) @binding(1) var depths: texture_depth_2d;
@group(1) @binding(2) var normals: texture_2d<f32>;
@group(1) @binding(3) var motion: texture_2d<f32>;
// The last picture, and what `bloom.wgsl` made of it: mips from half of its
// size down.
@group(1) @binding(4) var history: texture_2d<f32>;
@group(1) @binding(5) var pyramid: texture_2d<f32>;

// Readings of the depth along a reflection, closer together where it starts.
const STEPS = 24;
const SPACING = 1.5;
// Times that the last step is halved to find where the reflection arrived.
const REFINEMENTS = 5;
// The picture does not tell how thick things are. What goes farther than this
// behind a surface passes behind it: meters, and a part of the distance.
const THICKNESS = 0.1;
const THICKNESS_GROWTH = 0.02;
// Rougher surfaces do without them: theirs would come from too much of the
// picture.
const FADE_START = 0.5;
const FADE_END = 0.7;
// Part of the picture along its edges where reflections fade.
const EDGE = 0.08;
// Reflections start this many pixels off their surface, or it would find itself.
const OFF_SURFACE = 1.0;

// Rougher than these, a surface starts and ends to need more than one
// reflection, which `fs_blur` takes from the pixels around.
const BLUR_START = 0.05;
const BLUR_END = 0.15;
// The most tilted microfacets are left out: they are rare, and noise.
const FACETS = 0.85;
const PI = 3.14159265;

// One of the microfacets of a surface, more likely the more there are of them.
// Any 4 x 4 pixels have 16 that cover them all evenly, and each picture that is
// joined turns them by a part of the golden ratio, or of its square.
fn microfacet(pixel: vec2u, normal: vec3f, roughness: f32) -> vec3f {
    let index = (((pixel.x + pixel.y) & 3u) << 2u) + (pixel.x & 3u);
    let even = vec2f(f32(index), f32(reverseBits(index) >> 28u)) / 16.0;
    let random = fract(even + globals.jitter.z * vec2f(0.618034, 0.381966));
    let alpha = roughness * roughness;
    let tilted = random.y * FACETS;
    let cos2 = (1.0 - tilted) / (1.0 + (alpha * alpha - 1.0) * tilted);
    let sine = sqrt(max(1.0 - cos2, 0.0));
    // Axes across the normal. From Duff et al. 2017.
    let side = select(-1.0, 1.0, normal.z >= 0.0);
    let a = -1.0 / (side + normal.z);
    let b = normal.x * normal.y * a;
    let x = vec3f(1.0 + side * normal.x * normal.x * a, side * b, -side * normal.x);
    let y = vec3f(b, side + normal.y * normal.y * a, -normal.y);
    let turn = 2.0 * PI * random.x;
    return (x * cos(turn) + y * sin(turn)) * sine + normal * sqrt(cos2);
}

// Between 0 and 1, spread evenly over neighboring pixels and over the pictures
// that are joined. By Jorge Jimenez.
fn noise(pixel: vec2f) -> f32 {
    let place = pixel + 5.588238 * globals.jitter.z;
    return fract(52.9829189 * fract(dot(place, vec2f(0.06711056, 0.00583715))));
}

// Meters from the surface of the picture to a place behind it. Negative in
// front of it.
fn meters_behind(place: vec3f) -> f32 {
    let last = vec2i(globals.screen.xy) - 1;
    let depth = textureLoad(depths, clamp(vec2i(place.xy), vec2i(0), last), 0);
    // Nothing is behind the sky.
    if depth == 0.0 {
        return -1.0;
    }
    return linear_depth(max(place.z, 1e-9)) - linear_depth(depth);
}

fn view_normal(pixel: vec2i) -> vec3f {
    let packed = textureLoad(normals, pixel, 0).xy;
    return (globals.view * vec4f(unpack_direction(packed), 0.0)).xyz;
}

// 1 inside of the picture, falling to 0 at its edges.
fn inside_picture(uv: vec2f) -> f32 {
    let room = saturate(min(uv, 1.0 - uv) / EDGE);
    return room.x * room.y;
}

// The last picture, over this many drawn pixels.
fn last_color(uv: vec2f, width: f32) -> vec3f {
    let level = log2(max(width * globals.detail.y, 1.0));
    let blurred = textureSampleLevel(pyramid, linear_sampler, uv, level - 1.0).rgb;
    if level >= 1.0 {
        return blurred;
    }
    return mix(textureSampleLevel(history, linear_sampler, uv, 0.0).rgb, blurred, level);
}

// a: how much to trust the color
@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = position.xy;
    let depth = textureLoad(depths, vec2i(pixel), 0);
    let roughness = textureLoad(normals, vec2i(pixel), 0).z;
    if globals.jitter.w == 0.0 || depth == 0.0 || roughness >= FADE_END {
        return vec4f(0.0);
    }
    let normal = view_normal(vec2i(pixel));
    let looking = view_direction(pixel);
    var direction = reflect(looking, microfacet(vec2u(pixel), normal, roughness));
    if dot(direction, normal) <= 0.0 {
        direction = reflect(looking, normal);
    }
    let point = view_position(pixel, depth);
    let start = point + (normal - looking) * OFF_SURFACE * pixel_size(-point.z);

    // Goes very far or, towards the camera, to where drawing starts.
    let farthest = linear_depth(1e-6);
    var reach = farthest;
    if direction.z < -1e-4 {
        reach = (farthest + start.z) / -direction.z;
    } else if direction.z > 1e-4 {
        reach = (-start.z - linear_depth(1.0)) / direction.z;
    }
    // A straight line is also straight in pixels and depth, with any projection.
    let first = picture_place(start);
    var line = picture_place(start + direction * clamp(reach, 0.0, farthest)) - first;
    // Nothing is known outside of the picture.
    let room = select(first.xy, globals.screen.xy - first.xy, line.xy > vec2f(0.0));
    let parts = room / max(abs(line.xy), vec2f(1e-6));
    line *= saturate(min(parts.x, parts.y));

    let begin = noise(pixel);
    // The last part of the line known to be in front of everything.
    var front = 0.0;
    var is_hidden = false;
    for (var i = 0; i < STEPS; i++) {
        var part = pow((f32(i) + begin) / f32(STEPS), SPACING);
        var behind = meters_behind(first + line * part);
        if behind <= 0.0 {
            front = part;
            is_hidden = false;
            continue;
        }
        if !is_hidden {
            for (var j = 0; j < REFINEMENTS; j++) {
                let middle = (front + part) * 0.5;
                let found = meters_behind(first + line * middle);
                if found > 0.0 {
                    part = middle;
                    behind = found;
                } else {
                    front = middle;
                }
            }
        }
        is_hidden = true;
        let place = first + line * part;
        let thickness = THICKNESS + THICKNESS_GROWTH * linear_depth(place.z);
        // The picture only has the side of things that faces the camera.
        let facing = -dot(direction, view_normal(vec2i(place.xy)));
        if behind >= thickness || facing <= 0.0 {
            continue;
        }

        let uv = (place.xy * globals.screen.zw) - globals.jitter.xy * vec2f(0.5, -0.5);
        let before = uv - textureLoad(motion, vec2i(place.xy), 0).xy;
        let hit = view_position(place.xy, place.z);
        // Stands for the reflections close to it. Half of the microfacets turn
        // less than the square of the roughness.
        let width = roughness * roughness * distance(hit, point) / pixel_size(-hit.z);
        let trust = inside_picture(uv) * inside_picture(before)
            * (1.0 - smoothstep(FADE_START, FADE_END, roughness))
            * (1.0 - smoothstep(0.5, 1.0, behind / thickness))
            * saturate(facing * 20.0);
        let color = last_color(before, width) * globals.temporal.x;
        return vec4f(min(color, vec3f(65000.0)), trust);
    }
    return vec4f(0.0);
}

// What `fs_main` found.
@group(1) @binding(3) var found: texture_2d<f32>;

// How far from the plane of the surface a neighbor may be, in pixels.
const PLANE_REACH = 4.0;
// And how different its roughness.
const ROUGHNESS_REACH = 0.1;

// Averages 4 x 4 pixels of the same surface, each with another reflection.
@fragment
fn fs_blur(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = position.xy;
    let own = textureLoad(found, vec2i(pixel), 0);
    let depth = textureLoad(depths, vec2i(pixel), 0);
    let roughness = textureLoad(normals, vec2i(pixel), 0).z;
    if depth == 0.0 || roughness <= BLUR_START || roughness >= FADE_END {
        return own;
    }
    let normal = view_normal(vec2i(pixel));
    let point = view_position(pixel, depth);
    let height = dot(point, normal);
    let reach = PLANE_REACH * pixel_size(-point.z);

    // No pixel is in the middle of 4 x 4: they start 2 before it in a picture
    // and 1 before it in the next. Each corner is where four of them meet.
    let first = pixel - 1.5 + f32(u32(globals.jitter.z) & 1u);
    var color = vec3f(0.0);
    var trust = 0.0;
    var bright = 0.0;
    var total = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let corner = first + 2.0 * vec2f(f32(i & 1u), f32(i >> 1u));
        let uv = corner * globals.screen.zw;
        // In the order that all of them are gathered.
        let low = view_plane(corner - 0.5);
        let high = view_plane(corner + 0.5);
        let across = vec4f(low.x, high.x, high.x, low.x) * normal.x
            + vec4f(high.y, high.y, low.y, low.y) * normal.y;
        let near = textureGather(depths, linear_sampler, uv);
        let ahead = linear_depths(near);
        let away = across * view_scales(ahead) - ahead * normal.z - height;
        let other = textureGather(2, normals, linear_sampler, uv) - roughness;
        // The sky would be infinitely far.
        let same = select(saturate(1.0 - abs(away) / reach), vec4f(0.0), near == vec4f(0.0))
            * saturate(1.0 - abs(other) / ROUGHNESS_REACH);
        let r = textureGather(0, found, linear_sampler, uv);
        let g = textureGather(1, found, linear_sampler, uv);
        let b = textureGather(2, found, linear_sampler, uv);
        let known = textureGather(3, found, linear_sampler, uv) * same;
        // Very bright ones count less, or they would flicker by themselves.
        let weight = known / (1.0 + max(r, max(g, b)));
        color += vec3f(dot(r, weight), dot(g, weight), dot(b, weight));
        bright += dot(weight, vec4f(1.0));
        trust += dot(known, vec4f(1.0));
        total += dot(same, vec4f(1.0));
    }
    if bright <= 0.0 || total <= 0.0 {
        return vec4f(0.0);
    }
    let blurred = vec4f(color / bright, trust / total);
    return mix(own, blurred, smoothstep(BLUR_START, BLUR_END, roughness));
}
