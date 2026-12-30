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

// How many drawn pixels to follow an edge to each side.
const EDGE_REACH = 8;
// The difference that makes an edge: where it starts to count and where it counts in
// full, in parts of the brighter side. And in the dark, where none would show.
const EDGE_START = 0.15;
const EDGE_FULL = 0.3;
const EDGE_DARK = 0.02;

// A drawn color times its weight, and the weight.
fn weighted_color(cell: vec2i) -> vec4f {
    let color = new_color(clamp(cell, vec2i(0), vec2i(globals.screen.xy) - 1));
    return vec4f(color, 1.0) * sample_weight(color);
}

fn edge_light(cell: vec2i) -> f32 {
    return to_ycocg(weighted_color(cell).rgb).x;
}

struct Edge {
    // As `weighted_color`.
    color: vec4f,
    // From 0, for no edge.
    part: f32,
}

// Where an edge goes one pixel up or down. It is between `cell` and the one `across`
// from it, whose lights are half of `step` away from `middle`. x: how far along `way`.
// y: how far the line is there from between the two, towards `across`
fn edge_end(cell: vec2i, across: vec2i, way: vec2i, middle: f32, step: f32) -> vec2f {
    for (var i = 1; i <= EDGE_REACH; i++) {
        let next = cell + way * i;
        let change = (edge_light(next) + edge_light(next + across)) * 0.5 - middle;
        if abs(change) >= abs(step) * 0.25 {
            return vec2f(f32(i) - 0.5, select(0.5, -0.5, change * step > 0.0));
        }
    }
    return vec2f(f32(EDGE_REACH) + 0.5, 0.0);
}

// What is at `place` if the steps along an edge are of a straight line: it goes
// through the middle of each step. For what just came into the picture, as in a
// quick turn, where no other picture tells. From Reshetov's "Morphological
// Antialiasing" and Lottes' FXAA, but drawn with the pixels of the final picture.
fn on_edge(place: vec2f, pixels: vec2f) -> Edge {
    let cell = vec2i(floor(place));
    let own = edge_light(cell);
    let up = edge_light(cell + vec2i(0, -1));
    let down = edge_light(cell + vec2i(0, 1));
    let left = edge_light(cell + vec2i(-1, 0));
    let right = edge_light(cell + vec2i(1, 0));
    let most = max(own, max(max(up, down), max(left, right)));
    let least = min(own, min(min(up, down), min(left, right)));
    if most - least < max(EDGE_START * most, EDGE_DARK) {
        return Edge(vec4f(0.0), 0.0);
    }
    let up_left = edge_light(cell + vec2i(-1, -1));
    let up_right = edge_light(cell + vec2i(1, -1));
    let down_left = edge_light(cell + vec2i(-1, 1));
    let down_right = edge_light(cell + vec2i(1, 1));
    let flat_bend = abs(up_left + down_left - 2.0 * left) + 2.0 * abs(up + down - 2.0 * own)
        + abs(up_right + down_right - 2.0 * right);
    let steep_bend = abs(up_left + up_right - 2.0 * up) + 2.0 * abs(left + right - 2.0 * own)
        + abs(down_left + down_right - 2.0 * down);
    let is_flat = flat_bend >= steep_bend;
    let along = select(vec2i(0, 1), vec2i(1, 0), is_flat);
    let before = select(left, up, is_flat);
    let after = select(right, down, is_flat);
    // The edge is on the side that differs the most.
    let is_after = abs(after - own) >= abs(before - own);
    let across = (vec2i(1) - along) * select(-1, 1, is_after);
    let beyond = select(before, after, is_after);
    let step = beyond - own;
    let middle = (own + beyond) * 0.5;

    let inside = place - vec2f(cell) - 0.5;
    let at = dot(inside, vec2f(along));
    let first = edge_end(cell, across, -along, middle, step);
    let second = edge_end(cell, across, along, middle, step);
    // Each half of the line goes from the middle of a step to between the pixels.
    let size = first.x + second.x;
    let height = first.y * max(1.0 - 2.0 * (first.x + at) / size, 0.0)
        + second.y * max(1.0 - 2.0 * (second.x - at) / size, 0.0);
    let beyond_line = dot(inside, vec2f(across)) - 0.5 - height;
    let part = saturate(0.5 + beyond_line * abs(dot(vec2f(across), pixels)));
    let strength = abs(step) / max(max(own, beyond), 1e-4);
    return Edge(
        mix(weighted_color(cell), weighted_color(cell + across), part),
        smoothstep(EDGE_START, EDGE_FULL, strength) * smoothstep(EDGE_DARK, 2.0 * EDGE_DARK, abs(step)),
    );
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
    let place = moved_uv * globals.screen.xy;
    let around = look_around(place, pixels);
    if globals.temporal.z == 1.0 {
        let color = around.focused.rgb / around.focused.a;
        return add_weighted_to_still(color, around.focused.a, vec2i(position.xy));
    }

    let moved = textureLoad(motion, around.closest, 0).xy;
    let moving = saturate(length(moved * size));
    // On average a picture finds out this much.
    let usual = PI / FOCUS / (pixels.x * pixels.y);
    let focus = max(around.focus, 1e-4);
    let found = mix(focus, usual, EVEN_MOVING * moving);
    let before = uv - moved;
    let is_first = globals.temporal.y == 0.0 || any(before < vec2f(0.0)) || any(before > vec2f(1.0));
    // For `NEW_PART` to mean the same as with every pixel.
    let steady_part = mix(NEW_PART, NEW_PART_MOVING, moving);
    let known = select(min(
        textureSampleLevel(history, linear_sampler, before, 0.0).a,
        // After a change of the light, the count is lower than what is in the history.
        usual * min(1.0 / steady_part - 1.0, globals.temporal.y),
    ), 0.0, is_first);
    var alone = around.alone / around.alone_focus;
    if known < 1.0 {
        let edge = on_edge(place, pixels);
        alone = mix(alone, edge.color, edge.part);
    }
    if is_first {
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

    let part = found / (known + found);
    // While little is known, the drawn pixels would show.
    let color = mix(alone, around.focused / focus, saturate(known));
    let joined = mix(old_weighted, color.rgb, part) / mix(max(old_weight, 1e-5), color.a, part);
    return vec4f(min(joined, vec3f(65000.0)), known + found);
}
