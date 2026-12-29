// In place of `fs_main` of `temporal.wgsl`, when fewer pixels are drawn than the
// picture has. Each drawn picture is moved by a fraction of a pixel, so in time
// they pass by every pixel of the final one.

// How fast a drawn pixel counts less with its distance, in pixels of the final
// picture. Low blurs it, high takes longer to find every pixel.
const FOCUS = 3.0;
// The same in drawn pixels, for where there is no history: it hides them.
const FOCUS_ALONE = 2.3;
// How alike the pixels of what moves count what a picture shows them, however near
// what was drawn is. Its history is short: pixels next to each other would be made of
// different pictures, which shows as teeth along the edges.
const EVEN_MOVING = 0.7;
// Of a gaussian over the whole plane.
const PI = 3.14159265;

struct Around {
    // Sums of the colors, each times its weight, and of the weights.
    focused: vec4f,
    alone: vec4f,
    // Of how near the drawn pixels are, without how bright they are.
    focus: f32,
    alone_focus: f32,
    // Of the colors around, as in `fs_main`.
    mean: vec3f,
    spread: vec3f,
    least: vec3f,
    most: vec3f,
    // The surface closest to the camera.
    closest: vec2i,
}

// What was drawn around `place`, in drawn pixels.
fn look_around(place: vec2f, pixels: vec2f) -> Around {
    var found: Around;
    found.least = vec3f(1e9);
    found.most = vec3f(-1e9);
    let center = vec2i(floor(place));
    let last = vec2i(globals.screen.xy) - 1;
    var closest_depth = -1.0;
    var squares = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = center + vec2i(x, y);
            let near = clamp(cell, vec2i(0), last);
            let near_depth = textureLoad(depth, near, 0);
            if near_depth > closest_depth {
                closest_depth = near_depth;
                found.closest = near;
            }
            let color = new_color(near);
            let weight = sample_weight(color);
            let away = vec2f(cell) + 0.5 - place;
            let focus = exp(-FOCUS * dot(away * pixels, away * pixels));
            let alone = exp(-FOCUS_ALONE * dot(away, away));
            let weighted = vec4f(color * weight, weight);
            found.focused += weighted * focus;
            found.focus += focus;
            found.alone += weighted * alone;
            found.alone_focus += alone;
            let value = to_ycocg(weighted.rgb);
            found.mean += value / 9.0;
            squares += value * value / 9.0;
            found.least = min(found.least, value);
            found.most = max(found.most, value);
        }
    }
    found.spread = SPREAD * sqrt(max(squares - found.mean * found.mean, vec3f(0.0)));
    return found;
}

// a: how much the pictures so far found out about this pixel, 1 for each one
// that drew its center
@fragment
fn fs_upscale(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let size = globals.output.xy;
    let uv = position.xy * globals.output.zw;
    // The jitter moves what is drawn.
    let moved_uv = uv + globals.jitter.xy * vec2f(0.5, -0.5);
    // Pixels of the final picture in a drawn one.
    let pixels = size * globals.screen.zw;
    let around = look_around(moved_uv * globals.screen.xy, pixels);
    if globals.temporal.z == 1.0 {
        let color = around.focused.rgb / around.focused.a;
        return add_weighted_to_still(color, around.focused.a, vec2i(position.xy));
    }

    let moved = textureLoad(motion, around.closest, 0).xy;
    let moving = saturate(length(moved * size));
    let alone = around.alone / around.alone_focus;
    // On average a picture finds out this much.
    let usual = PI / FOCUS / (pixels.x * pixels.y);
    let focus = max(around.focus, 1e-4);
    let found = mix(focus, usual, EVEN_MOVING * moving);
    let before = uv - moved;
    if globals.temporal.y == 0.0 || any(before < vec2f(0.0)) || any(before > vec2f(1.0)) {
        return vec4f(alone.rgb / alone.a, min(focus, 1.0));
    }

    let old = min(read_history(before, size) * globals.temporal.x, vec3f(65000.0));
    let offset = to_ycocg(old * sample_weight(old)) - around.mean;
    let limits = select(around.mean - around.least, around.most - around.mean, offset > vec3f(0.0));
    let reach = min(around.spread, limits) + 1e-4;
    let excess = abs(offset) / reach;
    let clipped = around.mean + offset / max(1.0, max(excess.x, max(excess.y, excess.z)));
    let old_weighted = max(from_ycocg(clipped), vec3f(0.0));
    let old_weight = 1.0 - max(old_weighted.r, max(old_weighted.g, old_weighted.b));

    // For `NEW_PART` to mean the same as with every pixel.
    let steady_part = mix(NEW_PART, NEW_PART_MOVING, moving);
    let known = min(
        textureSampleLevel(history, linear_sampler, before, 0.0).a,
        usual * (1.0 / steady_part - 1.0),
    );
    let part = found / (known + found);
    // While little is known, the drawn pixels would show.
    let color = mix(alone, around.focused / focus, saturate(known));
    let joined = mix(old_weighted, color.rgb, part) / mix(max(old_weight, 1e-5), color.a, part);
    return vec4f(min(joined, vec3f(65000.0)), known + found);
}
