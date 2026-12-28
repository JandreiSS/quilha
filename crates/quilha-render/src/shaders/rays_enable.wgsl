// Goes first in the shaders that trace rays: WGSL wants these before anything
// else.
enable wgpu_ray_query;
enable wgpu_binding_array;
