// The sky gradient and the sun disc.

// Without the sun. `environment.rs` integrates this same gradient, so both
// must change together.
fn sky_color(direction: vec3f) -> vec3f {
    if direction.y < 0.0 {
        return mix(globals.horizon.rgb, globals.ground.rgb, smoothstep(0.0, 0.3, -direction.y));
    }
    return mix(globals.horizon.rgb, globals.zenith.rgb, sqrt(direction.y));
}

struct SkyVaryings {
    @builtin(position) position: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyVaryings {
    let ndc = vec2f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0);
    // Depth 0 is infinitely far: the sky only fills what nothing covered.
    return SkyVaryings(vec4f(ndc, 0.0, 1.0), ndc);
}

@fragment
fn fs_sky(in: SkyVaryings) -> @location(0) vec4f {
    let near = globals.sky_directions * vec4f(in.ndc, 1.0, 1.0);
    let direction = normalize(near.xyz / near.w);
    let glow = pow(max(dot(direction, globals.to_sun.xyz), 0.0), 800.0);
    return vec4f(expose(sky_color(direction) + globals.sun_color.rgb * glow), 1.0);
}
