//! The meshes of the scene as rays find them: copies of all of them in one pair
//! of buffers, and the structures of the GPU that tell what a ray meets.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3, Vec4};

use crate::mesh::{Mesh, Vertex};
use crate::renderer::Draw;
use crate::{Gpu, Sight};

/// The most vertices that a dispatch takes, in groups of 64.
const TASK_VERTICES: u32 = 65535 * 64;
/// Uniforms read at an offset must start at a multiple of this.
const TASK_STRIDE: usize = 256;
/// The number of a thing has 24 bits in the structure.
const MOST_THINGS: usize = 1 << 24;

/// Matches `Task` in `bend.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BendTask {
    skin: [u32; 4],
    first: u32,
    bent: u32,
    count: u32,
    done: u32,
}

/// Where the copy of a mesh starts.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub vertex: u32,
    pub index: u32,
}

/// What rays find of a mesh, on its own.
struct Structure {
    blas: wgpu::Blas,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
}

/// A mesh in a pose, whose structure is made again every frame.
struct Bent {
    kind: Kind,
    structure: Structure,
    /// Of its bent copy.
    first_vertex: u32,
}

/// The mesh, and whether its material has holes.
type Kind = (usize, bool);

pub(crate) struct Geometry {
    /// The copies and, after them, the bent meshes.
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// One for each mesh copied so far.
    places: Vec<Place>,
    /// How much the copies take.
    used: Place,
    fixed: HashMap<Kind, Structure>,
    /// Those of `fixed` that the next frame makes.
    new: Vec<Kind>,
    bent: Vec<Bent>,
    tasks: Option<(wgpu::BindGroup, Vec<u32>)>,
    top: wgpu::Tlas,
    /// How many of its places the last frame used.
    placed: usize,
}

impl Geometry {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            vertices: vertex_buffer(device, 1),
            indices: index_buffer(device, 3),
            places: Vec::new(),
            used: Place {
                vertex: 0,
                index: 0,
            },
            fixed: HashMap::new(),
            new: Vec::new(),
            bent: Vec::new(),
            tasks: None,
            top: top(device, 64),
            placed: 0,
        }
    }

    /// The structure of everything, the vertices and the indices.
    pub fn resources(&self) -> [wgpu::BindingResource<'_>; 3] {
        [
            self.top.as_binding(),
            self.vertices.as_entire_binding(),
            self.indices.as_entire_binding(),
        ]
    }

    /// Gets ready for [`Geometry::bend`] and [`Geometry::build`]. Returns where
    /// each of `draws` is, and whether [`Geometry::resources`] are other ones.
    ///
    /// `skins` are the influences and the joints of the renderer. The error tells
    /// why the scene is too large for this GPU.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        meshes: &[Mesh],
        draws: &[Draw],
        skins: [&wgpu::Buffer; 2],
    ) -> Result<(Vec<Place>, bool), String> {
        let poses = draws.iter().filter(|draw| is_bent(draw));
        let bent_vertices = poses.map(|draw| u64::from(meshes[draw.mesh].vertex_count));
        let mut is_new = self.copy(gpu, meshes, bent_vertices.sum())?;
        let device = &gpu.device;

        let mut last = std::mem::take(&mut self.bent);
        let mut next_vertex = self.used.vertex;
        let mut places = Vec::with_capacity(draws.len());
        let mut tasks = Vec::new();
        self.new.clear();
        for draw in draws {
            let kind = (draw.mesh, draw.has_holes);
            let mesh = &meshes[draw.mesh];
            let place = self.places[draw.mesh];
            let mut first_vertex = place.vertex;
            if let Some([influence, joint, _]) = draw.bent.filter(|_| is_bent(draw)) {
                first_vertex = next_vertex;
                next_vertex += mesh.vertex_count;
                // One of the last frame will do, as they are made again.
                let structure = match last.iter().position(|bent| bent.kind == kind) {
                    Some(index) => last.swap_remove(index).structure,
                    None => Structure::new(device, mesh, draw.has_holes, true),
                };
                self.bent.push(Bent {
                    kind,
                    structure,
                    first_vertex,
                });
                for done in (0..mesh.vertex_count).step_by(TASK_VERTICES as usize) {
                    tasks.push(BendTask {
                        skin: [influence as u32 + 1, joint as u32, 0, 0],
                        first: place.vertex,
                        bent: first_vertex,
                        count: (mesh.vertex_count - done).min(TASK_VERTICES),
                        done,
                    });
                }
            } else if draw.sight != Sight::Camera {
                self.fixed.entry(kind).or_insert_with(|| {
                    self.new.push(kind);
                    Structure::new(device, mesh, draw.has_holes, false)
                });
            }
            places.push(Place {
                vertex: first_vertex,
                ..place
            });
        }
        self.tasks = (!tasks.is_empty()).then(|| self.task_inputs(gpu, layout, &tasks, skins));
        is_new |= self.place(device, draws);
        Ok((places, is_new))
    }

    /// Copies the meshes that are not here yet, with room for the bent ones.
    /// Returns whether the buffers are others.
    fn copy(&mut self, gpu: &Gpu, meshes: &[Mesh], bent_vertices: u64) -> Result<bool, String> {
        let first_new = self.places.len();
        let mut total = [self.used.vertex, self.used.index].map(u64::from);
        let mut places = Vec::new();
        for mesh in &meshes[first_new..] {
            places.push(total);
            total[0] += u64::from(mesh.vertex_count);
            total[1] += u64::from(mesh.index_count);
        }
        let limits = gpu.device.limits();
        let max_bytes = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let sizes = [size_of::<Vertex>() as u64, size_of::<u32>() as u64];
        let needed = [total[0] + bent_vertices, total[1]];
        for (name, needed, size) in [
            ("vertices", needed[0], sizes[0]),
            ("indices", needed[1], sizes[1]),
        ] {
            // Their numbers have 32 bits.
            let max = (max_bytes / size).min(u64::from(u32::MAX));
            if needed > max {
                return Err(format!(
                    "the meshes have {needed} {name} in all and this GPU takes {max}. Use fewer \
                     or simpler meshes"
                ));
            }
        }
        let grown = |needed: u64, size: u64| (needed + needed / 4).min(max_bytes / size);
        let device = &gpu.device;
        let has_new_vertices = needed[0] * sizes[0] > self.vertices.size();
        if has_new_vertices {
            self.vertices = vertex_buffer(device, grown(needed[0], sizes[0]));
        }
        let has_new_indices = needed[1] * sizes[1] > self.indices.size();
        if has_new_indices {
            self.indices = index_buffer(device, grown(needed[1], sizes[1]));
        }
        self.places.extend(places.iter().map(|place| Place {
            vertex: place[0] as u32,
            index: place[1] as u32,
        }));
        self.used = Place {
            vertex: total[0] as u32,
            index: total[1] as u32,
        };
        if first_new < meshes.len() || has_new_vertices || has_new_indices {
            let mut encoder = device.create_command_encoder(&Default::default());
            for (index, (mesh, place)) in meshes.iter().zip(&self.places).enumerate() {
                let mut copy = |from: &wgpu::Buffer, to: &wgpu::Buffer, first, size, count| {
                    let start = u64::from(first) * size;
                    let bytes = u64::from(count) * size;
                    encoder.copy_buffer_to_buffer(from, 0, to, start, bytes);
                };
                if index >= first_new || has_new_vertices {
                    let count = mesh.vertex_count;
                    copy(
                        &mesh.vertices,
                        &self.vertices,
                        place.vertex,
                        sizes[0],
                        count,
                    );
                }
                if index >= first_new || has_new_indices {
                    let count = mesh.index_count;
                    copy(&mesh.indices, &self.indices, place.index, sizes[1], count);
                }
            }
            gpu.queue.submit([encoder.finish()]);
        }
        Ok(has_new_vertices || has_new_indices)
    }

    /// The inputs of the shader that bends, and how many groups each task takes.
    fn task_inputs(
        &self,
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        tasks: &[BendTask],
        [influences, joints]: [&wgpu::Buffer; 2],
    ) -> (wgpu::BindGroup, Vec<u32>) {
        let mut bytes = vec![0; tasks.len() * TASK_STRIDE];
        for (task, slot) in tasks.iter().zip(bytes.chunks_mut(TASK_STRIDE)) {
            slot[..size_of::<BendTask>()].copy_from_slice(bytemuck::bytes_of(task));
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bend tasks"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&buffer, 0, &bytes);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let inputs = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bend"),
            layout,
            entries: &[
                entry(14, influences.as_entire_binding()),
                entry(15, joints.as_entire_binding()),
                entry(16, self.vertices.as_entire_binding()),
                entry(
                    17,
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<BendTask>() as u64),
                    }),
                ),
            ],
        });
        let groups = tasks.iter().map(|task| task.count.div_ceil(64)).collect();
        (inputs, groups)
    }

    /// Puts everything in its place. Returns whether the structure is another.
    fn place(&mut self, device: &wgpu::Device, draws: &[Draw]) -> bool {
        let most = MOST_THINGS.min(device.limits().max_tlas_instance_count as usize);
        let count = draws.len().min(most);
        let is_new = count > self.top.get().len();
        if is_new {
            self.top = top(device, count.next_power_of_two().min(most) as u32);
            self.placed = 0;
        }
        let mut bent = self.bent.iter();
        for (index, draw) in draws[..count].iter().enumerate() {
            let structure = if draw.sight == Sight::Camera {
                None
            } else if draw.bent.is_some() {
                bent.next().map(|bent| &bent.structure)
            } else {
                self.fixed.get(&(draw.mesh, draw.has_holes))
            };
            // The GPU has no answer for numbers that are not finite.
            let structure = structure.filter(|_| draw.bounds.is_finite());
            self.top[index] = structure
                .zip(rows(draw.transform))
                .map(|(structure, rows)| {
                    wgpu::TlasInstance::new(&structure.blas, rows, index as u32, 0xff)
                });
        }
        if count < self.placed {
            self.top[count..self.placed].fill(None);
        }
        self.placed = count;
        is_new
    }

    /// Whether any mesh is in a pose.
    pub fn bends(&self) -> bool {
        self.tasks.is_some()
    }

    /// Puts the skinned meshes in their poses.
    pub fn bend(&self, encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline) {
        let Some((inputs, groups)) = &self.tasks else {
            return;
        };
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        for (&groups, offset) in groups.iter().zip((0..).step_by(TASK_STRIDE)) {
            pass.set_bind_group(0, inputs, &[offset]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
    }

    /// Makes the structures that are new or changed, and the one of everything.
    pub fn build(&self, encoder: &mut wgpu::CommandEncoder) {
        let new = self.new.iter().filter_map(|&kind| {
            let vertex = self.places[kind.0].vertex;
            Some(self.entry(self.fixed.get(&kind)?, kind, vertex))
        });
        let bent = self.bent.iter();
        let bent = bent.map(|bent| self.entry(&bent.structure, bent.kind, bent.first_vertex));
        // Together, as no structure may be newer than the one it is in.
        let entries: Vec<_> = new.chain(bent).collect();
        encoder.build_acceleration_structures(&entries, [&self.top]);
    }

    fn entry<'a>(
        &'a self,
        structure: &'a Structure,
        (mesh, _): Kind,
        first_vertex: u32,
    ) -> wgpu::BlasBuildEntry<'a> {
        wgpu::BlasBuildEntry {
            blas: &structure.blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size: &structure.size,
                vertex_buffer: &self.vertices,
                first_vertex,
                vertex_stride: size_of::<Vertex>() as u64,
                index_buffer: Some(&self.indices),
                first_index: Some(self.places[mesh].index),
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        }
    }
}

impl Structure {
    fn new(device: &wgpu::Device, mesh: &Mesh, has_holes: bool, is_bent: bool) -> Self {
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: mesh.vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(mesh.index_count),
            // What is not opaque asks the shader about each triangle it meets.
            flags: if has_holes {
                wgpu::AccelerationStructureGeometryFlags::empty()
            } else {
                wgpu::AccelerationStructureGeometryFlags::OPAQUE
            },
        };
        let blas = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("mesh"),
                flags: if is_bent {
                    wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD
                } else {
                    wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE
                },
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        Self { blas, size }
    }
}

/// Whether rays find it in a pose.
fn is_bent(draw: &Draw) -> bool {
    draw.bent.is_some() && draw.sight != Sight::Camera
}

fn top(device: &wgpu::Device, max_instances: u32) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("scene"),
        max_instances,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    })
}

/// What is flat gets this much of the axis it lost, in meters. Less than how far
/// from surfaces rays start.
const THICKNESS: f32 = 1e-5;

/// The first three rows. `None` for what no ray can meet: a line, a point, or places
/// that are not finite.
fn rows(transform: Mat4) -> Option<[f32; 12]> {
    if !transform.is_finite() {
        return None;
    }
    let mut transform = transform;
    if !Mat3::from_mat4(transform).determinant().is_normal() {
        // It is drawn as long as it has an area, but the GPU cannot take rays to a
        // space without volume.
        let matrix = Mat3::from_mat4(transform);
        let lost = across(matrix.transpose())?;
        let normal = across(matrix)?;
        for (axis, part) in lost.to_array().into_iter().enumerate() {
            *transform.col_mut(axis) += (normal * part * THICKNESS).extend(0.0);
        }
        if !Mat3::from_mat4(transform).determinant().is_normal() {
            return None;
        }
    }
    let rows = transform.transpose();
    let rows: [Vec4; 3] = [rows.x_axis, rows.y_axis, rows.z_axis];
    Some(bytemuck::cast(rows))
}

/// The direction perpendicular to all the columns, which are in one plane. `None` if
/// they are in one line.
fn across(matrix: Mat3) -> Option<Vec3> {
    let Mat3 {
        x_axis: x,
        y_axis: y,
        z_axis: z,
    } = matrix;
    let sides = [y.cross(z), z.cross(x), x.cross(y)];
    let largest = |a: &Vec3, b: &Vec3| a.length_squared().total_cmp(&b.length_squared());
    sides.into_iter().max_by(largest)?.try_normalize()
}

fn vertex_buffer(device: &wgpu::Device, count: u64) -> wgpu::Buffer {
    buffer(device, "ray vertices", count * size_of::<Vertex>() as u64)
}

fn index_buffer(device: &wgpu::Device, count: u64) -> wgpu::Buffer {
    buffer(device, "ray indices", count * size_of::<u32>() as u64)
}

fn buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::BLAS_INPUT
            | wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    #[test]
    fn what_is_flat_gets_a_little_volume() {
        let turned = Mat4::from_rotation_translation(Quat::from_rotation_x(0.7), Vec3::ONE);
        for axis in 0..3 {
            let mut scale = Vec3::new(20.0, 3.0, 0.5);
            scale[axis] = 0.0;
            let flat = turned * Mat4::from_scale(scale);
            let rows: [Vec4; 3] = bytemuck::cast(rows(flat).unwrap());
            for (row, before) in rows.into_iter().zip([0, 1, 2].map(|row| flat.row(row))) {
                let moved = (row - before).abs().max_element();
                assert!(moved <= THICKNESS, "{axis}: {moved}");
            }
            let matrix =
                Mat3::from_cols(rows[0].truncate(), rows[1].truncate(), rows[2].truncate());
            assert!(matrix.determinant().is_normal(), "{axis}");
        }
        // Flattened after it was turned: no column is zero.
        let squashed = Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0)) * turned;
        assert!(rows(squashed).is_some());
    }

    #[test]
    fn what_has_volume_stays_and_what_has_no_area_is_left_out() {
        let whole = Mat4::from_scale(Vec3::new(-1.0, 2.0, 1e-3));
        let rows_before: [Vec4; 3] = [0, 1, 2].map(|row| whole.row(row));
        assert_eq!(rows(whole), Some(bytemuck::cast(rows_before)));
        for scale in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
            assert_eq!(rows(Mat4::from_scale(scale)), None, "{scale}");
        }
        for scale in [f32::NAN, f32::INFINITY] {
            let broken = Mat4::from_scale(Vec3::new(1.0, scale, 0.0));
            assert_eq!(rows(broken), None, "{scale}");
        }
    }
}
