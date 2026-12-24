struct Varyings {
    @builtin(position) position: vec4f,
    @location(0) color: vec3f,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Varyings {
    var positions = array(vec2f(0.0, 0.7), vec2f(-0.7, -0.6), vec2f(0.7, -0.6));
    var colors = array(vec3f(1.0, 0.1, 0.1), vec3f(0.1, 1.0, 0.1), vec3f(0.1, 0.2, 1.0));
    var out: Varyings;
    // Depth 1 is the nearest value: Quilha uses reversed depth.
    out.position = vec4f(positions[index], 1.0, 1.0);
    out.color = colors[index];
    return out;
}

@fragment
fn fs_main(in: Varyings) -> @location(0) vec4f {
    return vec4f(in.color, 1.0);
}
