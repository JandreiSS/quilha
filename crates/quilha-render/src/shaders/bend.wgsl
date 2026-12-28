// Bends skinned meshes for the rays, as `scene.wgsl` does for the picture. They
// stay in the space of the mesh. Joined to `common.wgsl`.

// Must match `rays.wgsl`.
struct RayVertex {
    position: array<f32, 3>,
    normal: array<f32, 3>,
    uv: array<f32, 2>,
}

struct Task {
    // As `skin` of an instance.
    skin: vec4u,
    // The first vertex of the mesh and where to put it, bent.
    first: u32,
    bent: u32,
    count: u32,
    // Of the mesh, done by the tasks before this one.
    done: u32,
}

@group(0) @binding(16) var<storage, read_write> vertices: array<RayVertex>;
@group(0) @binding(17) var<uniform> task: Task;

@compute @workgroup_size(64)
fn cs_bend(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= task.count {
        return;
    }
    let index = task.done + id.x;
    let vertex = vertices[task.first + index];
    let bent = bend(task.skin, task.skin.y, index);
    let position = bent * vec4f(vertex.position[0], vertex.position[1], vertex.position[2], 1.0);
    let normal = bent * vec4f(vertex.normal[0], vertex.normal[1], vertex.normal[2], 0.0);
    vertices[task.bent + index] = RayVertex(
        array(position.x, position.y, position.z),
        array(normal.x, normal.y, normal.z),
        vertex.uv,
    );
}
