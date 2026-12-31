// Light from around, worked out ahead of time. Joined to `scene.wgsl`.

struct AroundLight {
    // On a matte surface, divided by pi.
    normal: vec3f,
    // In a reflection.
    mirrored: vec3f,
}

// Light that is not from the sun or the lamps. Inside the baked volume, that of
// the sky never counts: it would shine through walls. `facing` is the normal of
// the mesh.
fn light_around(world: vec3f, facing: vec3f, to_camera: vec3f, normal: vec3f, roughness: f32) -> AroundLight {
    let direction = reflect(-to_camera, normal);
    let seen = box_light(world, direction, roughness);
    let volume = volume_light(world, facing, to_camera, normal, direction, seen.a < 1.0);
    let beyond = mix(sky_light(direction, roughness), volume.mirrored, volume.part);
    return AroundLight(
        mix(sky_irradiance(normal), volume.normal, volume.part),
        seen.rgb + beyond * (1.0 - seen.a),
    );
}

// Light that is not from the sun or the lamps, on its way to the camera.
struct Indirect {
    matte: vec3f,
    mirrored: vec3f,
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
    let open = open_part(in.position.xy) * paint.open;
    // The picture knows by itself what is in the way of its light.
    let seen = picture_light(in.position.xy);
    let mirrored = mix(around.mirrored * reflected_part(open, n_v, paint.roughness), seen.rgb, seen.a);
    return Indirect(
        response.diffuse * around.normal * bounced_part(open, paint.color),
        response.specular * mirrored,
    );
}
