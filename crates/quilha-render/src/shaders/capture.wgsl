// What the probes of baked light see. Joined to `scene.wgsl`.

// Every surface counts as matte, or the small highlights of the sun and the
// lamps would fall on some of the few pixels of a probe and miss the others.
fn captured(in: Varyings, front: bool) -> vec4f {
    let paint = painted(in, front);
    let to_camera = normalize(globals.camera.xyz - in.world);
    let n_v = clamp(dot(paint.normal, to_camera), MIN_N_V, 1.0);
    let response = response(paint, n_v);
    let matte = response.diffuse + response.specular;

    let mesh_normal = normalize(in.normal);
    let own_normal = select(-mesh_normal, mesh_normal, front);
    let volume = volume_light(in.world, own_normal, to_camera, paint.normal, paint.normal, false);
    var lit = paint.emissive + matte * mix(sky_irradiance(paint.normal), volume.normal, volume.part);

    let none = vec3f(0.0);
    let point = Surface(paint.normal, own_normal, to_camera, n_v, 1.0, none, 0.0, none, matte);
    let sun = globals.sun_color.rgb * respond(point, globals.to_sun.xyz);
    if any(sun > none) {
        lit += sun * sun_shadow(in.world, own_normal);
    }
    lit += lamp_light(point, in.world, in.position.xy);
    return vec4f(expose(lit), 1.0);
}

// The back of what has only one side is the inside of something solid, marked
// by an alpha of 0.
@fragment
fn fs_capture(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let color = captured(in, front);
    return select(vec4f(0.0), color, front);
}

@fragment
fn fs_capture_double(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return captured(in, front);
}

// The sun is left out: it lights surfaces by itself.
@fragment
fn fs_sky_capture(in: SkyVaryings) -> @location(0) vec4f {
    return vec4f(expose(sky_color(sky_direction(in.ndc))), 1.0);
}
