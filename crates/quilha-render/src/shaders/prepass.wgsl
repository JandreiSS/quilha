// What the effects of the picture need to know about the closest surface of
// each pixel. Joined to `scene.wgsl`, whose vertex shaders it shares.

struct Prepass {
    // xy: normal, z: roughness
    @location(0) normal: vec4f,
    // How far the surface moved in the picture since the previous frame, in UV.
    @location(1) motion: vec2f,
}

// Folds the sphere of directions into a square from -1 to 1.
fn pack_direction(direction: vec3f) -> vec2f {
    let flat = direction.xy / (abs(direction.x) + abs(direction.y) + abs(direction.z));
    let folded = (1.0 - abs(flat.yx)) * select(vec2f(-1.0), vec2f(1.0), flat >= vec2f(0.0));
    return select(folded, flat, direction.z >= 0.0);
}

// Between two places in clip space, the first with the jitter of this frame.
fn motion_between(current: vec4f, previous: vec4f) -> vec2f {
    let now = current.xy / current.w - globals.jitter.xy;
    // What was behind the camera had no place in the picture: this throws it
    // far out of it.
    let before = previous.xy / max(previous.w, 1e-6);
    return clamp((now - before) * vec2f(0.5, -0.5), vec2f(-100.0), vec2f(100.0));
}

@fragment
fn fs_prepass(in: Varyings, @builtin(front_facing) front: bool) -> Prepass {
    let alpha = material.base_color.a * sample(base_color_texture, base_color_sampler, in.uv).a;
    let surface = sample(metallic_roughness_texture, metallic_roughness_sampler, in.uv);
    let normal = seen_normal(in, front);
    let roughness = seen_roughness(instances[in.instance].color.a * surface.g, normal);
    if alpha < material.alpha_cutoff {
        discard;
    }
    let motion = motion_between(
        globals.view_projection * vec4f(in.world, 1.0),
        globals.previous_view_projection * vec4f(in.previous, 1.0),
    );
    return Prepass(vec4f(pack_direction(normal), roughness, 1.0), motion);
}

// The sky only moves when the camera turns.
@fragment
fn fs_sky_prepass(in: SkyVaryings) -> Prepass {
    let previous = globals.previous_sky * vec4f(sky_direction(in.ndc), 1.0);
    return Prepass(vec4f(0.0, 0.0, 1.0, 1.0), motion_between(vec4f(in.ndc, 0.0, 1.0), previous));
}
