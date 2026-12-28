// Joins the pictures of `path_scene.wgsl` in a plain average. Joined to `fog.wgsl`,
// whose air also gets the light from around by paths.

@group(1) @binding(2) var paths: texture_2d<f32>;
// The average so far. a: how many paths it has
@group(1) @binding(3) var last_sum: texture_2d<f32>;

// What the air on the way to a pixel sends back of the light from around. The
// rest of the fog knows only the sun and the lamps here, and covers the
// picture later: this makes up for that.
fn light_of_air(position: vec2f) -> vec3f {
    let depth = textureLoad(depths, vec2i(position), 0);
    let end = air_ahead(position, depth);
    let clear = clear_part(end);
    let looking = world_direction(view_direction(position));
    let start = world_place(view_start(position));
    var sum = vec3f(0.0);
    let count = u32(globals.paths.y);
    for (var path = 0u; path < count; path++) {
        // Other numbers than those of the surface.
        start_dice(vec2u(position), u32(globals.paths.x) + path + 0x40000000u);
        // More often where more light turns.
        let along = -log(1.0 - roll() * (1.0 - clear)) / globals.fog.a;
        let place = start + looking * min(along, end);
        sum += only_numbers(arriving_light(place, any_direction(roll2())));
    }
    let light = sum / f32(count) * globals.fog.rgb * (1.0 - clear);
    // Air thicker than this shows nothing behind it, not even this.
    return light * globals.to_sun.w / max(clear, 1e-6);
}

@fragment
fn fs_add(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2i(position.xy);
    var light = textureLoad(paths, pixel, 0).rgb;
    if globals.fog.a > 0.0 {
        light += light_of_air(position.xy);
    }
    let before = globals.paths.z;
    let count = globals.paths.y;
    if before == 0.0 {
        return vec4f(light, count);
    }
    let last = textureLoad(last_sum, pixel, 0).rgb;
    return vec4f(mix(last, light, count / (before + count)), before + count);
}

// The average, as the rest of the picture takes it.
@fragment
fn fs_mean(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let light = textureLoad(last_sum, vec2i(position.xy), 0).rgb;
    return vec4f(min(light, vec3f(65000.0)), 1.0);
}
