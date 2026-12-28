// Meshes lit by `paths.wgsl`. Joined to `scene.wgsl`, for the average of many
// pictures: exposed, but without the limits of 16-bit numbers.

@fragment
fn fs_paths(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let paint = painted(in, front);
    let offset = globals.camera.xyz - in.world * globals.camera.w;
    let distance = length(offset);
    let mesh_normal = normalize(in.normal);
    let own_normal = select(-mesh_normal, mesh_normal, front);
    let stop = stop_at(paint, own_normal, in.world, offset / distance);

    var sum = vec3f(0.0);
    let count = u32(globals.paths.y);
    for (var path = 0u; path < count; path++) {
        start_dice(vec2u(in.position.xy), u32(globals.paths.x) + path);
        sum += only_numbers(followed_light(stop));
    }
    let lit = paint.emissive + sum / f32(count);
    let haze = haze_part(distance) * globals.camera.w;
    return vec4f(mix(lit, globals.horizon.rgb, haze) * globals.to_sun.w, 1.0);
}
