// Light from around, from the rays of `ray_diffuse.wgsl` and `ray_mirror.wgsl` and
// from the probes of `ray_probes.wgsl`. Joined to `scene.wgsl` in place of
// `indirect_baked.wgsl`.

struct AroundLight {
    // On a matte surface, divided by pi.
    normal: vec3f,
    // In a reflection.
    mirrored: vec3f,
}

// Light that is not from the sun or the lamps, as the probes know it. Inside the
// volume, that of the sky never counts: it would shine through walls. `facing` is
// the normal of the mesh.
fn light_around(world: vec3f, facing: vec3f, to_camera: vec3f, normal: vec3f, roughness: f32) -> AroundLight {
    let direction = reflect(-to_camera, normal);
    let volume = volume_light(world, facing, to_camera, normal, direction, true);
    return AroundLight(
        mix(sky_irradiance(normal), volume.normal, volume.part),
        mix(sky_light(direction, roughness), volume.mirrored, volume.part),
    );
}

// Light that is not from the sun or the lamps, on its way to the camera.
struct Indirect {
    matte: vec3f,
    mirrored: vec3f,
}

fn brightness(light: vec3f) -> f32 {
    return dot(light, vec3f(0.2126, 0.7152, 0.0722));
}

fn indirect_light(
    in: Varyings,
    own_normal: vec3f,
    to_camera: vec3f,
    paint: Paint,
    n_v: f32,
    response: Response,
) -> Indirect {
    let around = light_around(in.world, own_normal, to_camera, paint.normal, paint.roughness);
    // In place of the occlusion there is the light itself.
    let last = textureDimensions(occlusion) - 1;
    let near = textureLoad(occlusion, min(vec2u(in.position.xy), last), 0);
    let matte = mix(around.normal, near.rgb / globals.to_sun.w, near.a) * paint.open;
    // What keeps light from the surface is also in the way of its reflections.
    let open = min(brightness(matte) / max(brightness(around.normal), 1e-6), 1.0);
    let seen = picture_light(in.position.xy);
    return Indirect(
        response.diffuse * matte,
        response.specular * mix(around.mirrored * open, seen.rgb, seen.a),
    );
}
