//! Which lamps reach each part of the picture. The view is cut into blocks, the
//! clusters, and each keeps one bit per lamp, so a pixel only looks at the
//! lamps of its own.

use glam::{Vec2, Vec3};

use crate::{Camera, Light, LightKind, Projection};

/// Columns, rows and depth slices. These and the number of lights must match
/// `lights.wgsl`.
pub(crate) const GRID: [usize; 3] = [16, 9, 24];
pub(crate) const CLUSTERS: usize = GRID[0] * GRID[1] * GRID[2];
pub(crate) const MAX_LIGHTS: usize = 256;
/// The first slice ends at this part of the reach of the farthest lamp. The
/// others would be too thin to be useful any closer.
const FIRST_SLICE: f32 = 1.0 / 128.0;

/// One bit per light.
pub(crate) type Mask = [u32; MAX_LIGHTS / 32];

pub(crate) struct Clusters {
    /// Slice by slice, then row by row from the top.
    pub masks: Vec<Mask>,
    /// The slice of a depth is `log2(depth) * scale + offset`, rounded down.
    pub depth_scale: f32,
    pub depth_offset: f32,
    /// Position in the scene of the light of each bit. Lights out of view are
    /// left out.
    pub lights: Vec<usize>,
    /// There were more lights in view than bits.
    pub overflow: bool,
}

/// What a light may touch, seen from the camera: right, up and forward.
#[derive(Clone, Copy)]
struct Reach {
    center: Vec3,
    radius: f32,
}

/// A stretch between two numbers.
#[derive(Clone, Copy)]
struct Span {
    min: f32,
    max: f32,
}

impl Span {
    fn distance(self, value: f32) -> f32 {
        (self.min - value).max(value - self.max).max(0.0)
    }
}

/// Assigns the `lights` in view to the clusters they reach.
pub(crate) fn assign(camera: &Camera, aspect: f32, lights: &[Light]) -> Clusters {
    let near = camera.near.max(0.0);
    let reaches: Vec<_> = lights
        .iter()
        .enumerate()
        .filter(|(_, light)| is_valid(light))
        .map(|(index, light)| (index, Reach::new(camera, light)))
        .filter(|(_, reach)| reach.center.z + reach.radius > near)
        .collect();
    let far = reaches
        .iter()
        .map(|(_, reach)| reach.center.z + reach.radius)
        .fold(near.max(1e-3) * 2.0, f32::max);
    let first = (far * FIRST_SLICE).max(near).max(1e-3);
    let exponential = (GRID[2] - 1) as f32;
    let depth_scale = exponential / (far / first).log2();
    let mut clusters = Clusters {
        masks: vec![Mask::default(); CLUSTERS],
        depth_scale,
        depth_offset: 1.0 - first.log2() * depth_scale,
        lights: Vec::new(),
        overflow: false,
    };

    let slices: [Span; GRID[2]] = std::array::from_fn(|slice| {
        let start = |slice: usize| first * (far / first).powf((slice as f32 - 1.0) / exponential);
        Span {
            min: if slice == 0 { near } else { start(slice) },
            max: start(slice + 1),
        }
    });
    let half = view_size(camera, aspect);
    // Sides of the boxes around the clusters of a slice.
    let sides = |slice: Span, half: f32, count: usize, index: usize| {
        let edge = |index: usize| (index as f32 / count as f32 * 2.0 - 1.0) * half;
        let (low, high) = (edge(index), edge(index + 1));
        match camera.projection {
            Projection::Perspective => Span {
                min: (low * slice.min).min(low * slice.max),
                max: (high * slice.min).max(high * slice.max),
            },
            Projection::Orthographic { .. } => Span {
                min: low,
                max: high,
            },
        }
    };
    let columns = slices.map(|slice| {
        std::array::from_fn::<_, { GRID[0] }, _>(|index| sides(slice, half.x, GRID[0], index))
    });
    let rows = slices.map(|slice| {
        // Rows are counted from the top.
        std::array::from_fn::<_, { GRID[1] }, _>(|index| {
            sides(slice, half.y, GRID[1], GRID[1] - 1 - index)
        })
    });

    for (index, reach) in reaches {
        let bit = clusters.lights.len();
        let mut in_view = false;
        // A little more than needed, against rounding.
        let limit = (reach.radius * 1.001).powi(2);
        for (slice, depth) in slices.iter().enumerate() {
            let left = limit - depth.distance(reach.center.z).powi(2);
            if left < 0.0 {
                continue;
            }
            for (row, span) in rows[slice].iter().enumerate() {
                let left = left - span.distance(reach.center.y).powi(2);
                if left < 0.0 {
                    continue;
                }
                for (column, span) in columns[slice].iter().enumerate() {
                    if span.distance(reach.center.x).powi(2) > left {
                        continue;
                    }
                    if bit == MAX_LIGHTS {
                        clusters.overflow = true;
                        return clusters;
                    }
                    in_view = true;
                    let cluster = (slice * GRID[1] + row) * GRID[0] + column;
                    clusters.masks[cluster][bit / 32] |= 1 << (bit % 32);
                }
            }
        }
        if in_view {
            clusters.lights.push(index);
        }
    }
    clusters
}

/// Every cluster with the first `lights`, for pictures taken from many places.
pub(crate) fn everywhere(lights: &[Light]) -> Clusters {
    let mut valid = lights
        .iter()
        .enumerate()
        .filter(|(_, light)| is_valid(light));
    let lights: Vec<_> = valid.by_ref().take(MAX_LIGHTS).map(|(i, _)| i).collect();
    let mut mask = Mask::default();
    for bit in 0..lights.len() {
        mask[bit / 32] |= 1 << (bit % 32);
    }
    Clusters {
        masks: vec![mask; CLUSTERS],
        depth_scale: 0.0,
        depth_offset: 0.0,
        lights,
        overflow: valid.next().is_some(),
    }
}

/// The others are not drawn: their numbers make no sense.
pub(crate) fn is_valid(light: &Light) -> bool {
    let kind = match light.kind {
        LightKind::Point => true,
        LightKind::Spot {
            direction,
            inner_angle,
            outer_angle,
        } => {
            direction.is_finite()
                && direction.length_squared() > 0.0
                && inner_angle.is_finite()
                && outer_angle.is_finite()
        }
    };
    kind && light.position.is_finite()
        && light.color.is_finite()
        && light.range.is_finite()
        && light.range > 0.0
}

/// Half of the width and height of what the camera sees: at one meter in
/// perspective, or at any distance.
fn view_size(camera: &Camera, aspect: f32) -> Vec2 {
    let y = match camera.projection {
        Projection::Perspective => (camera.fov_y * 0.5).tan(),
        Projection::Orthographic { height, .. } => height * 0.5,
    };
    Vec2::new(y * aspect, y)
}

impl Reach {
    fn new(camera: &Camera, light: &Light) -> Self {
        let (offset, radius) = match light.kind {
            // The smallest sphere around a cone.
            LightKind::Spot {
                direction,
                outer_angle,
                ..
            } if outer_angle.cos() > 0.0 => {
                let (sin, cos) = outer_angle.sin_cos();
                let (along, radius) = if cos > sin.abs() {
                    (0.5 / cos, 0.5 / cos)
                } else {
                    (cos, sin.abs())
                };
                (
                    direction.normalize_or_zero() * along * light.range,
                    radius * light.range,
                )
            }
            _ => (Vec3::ZERO, light.range),
        };
        let offset = light.position + offset - camera.position;
        let up = camera.right().cross(camera.forward());
        Self {
            center: Vec3::new(
                offset.dot(camera.right()),
                offset.dot(up),
                offset.dot(camera.forward()),
            ),
            radius,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f32 = 16.0 / 9.0;

    /// Evenly spread numbers from 0 to 1, always the same.
    struct Numbers(u32);

    impl Numbers {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1 << 24) as f32
        }

        fn vector(&mut self, scale: f32) -> Vec3 {
            (Vec3::new(self.next(), self.next(), self.next()) - 0.5) * scale
        }
    }

    fn cameras() -> [Camera; 2] {
        let camera = Camera {
            position: Vec3::new(3.0, 2.0, -5.0),
            ..Default::default()
        }
        .look_at(Vec3::new(-4.0, 0.0, 3.0));
        [
            camera,
            Camera {
                projection: Projection::Orthographic {
                    height: 12.0,
                    far: 100.0,
                },
                ..camera
            },
        ]
    }

    /// The mask the shader finds for a point, if it is in the picture.
    fn mask_at(clusters: &Clusters, camera: &Camera, point: Vec3) -> Option<Mask> {
        let depth = (point - camera.position).dot(camera.forward());
        let ndc = camera.view_projection(ASPECT).project_point3(point);
        if depth <= camera.near || ndc.x.abs() >= 1.0 || ndc.y.abs() >= 1.0 {
            return None;
        }
        let column = (ndc.x * 0.5 + 0.5) * GRID[0] as f32;
        let row = (0.5 - ndc.y * 0.5) * GRID[1] as f32;
        let slice = depth.log2() * clusters.depth_scale + clusters.depth_offset;
        let slice = slice.floor().clamp(0.0, (GRID[2] - 1) as f32) as usize;
        Some(clusters.masks[(slice * GRID[1] + row as usize) * GRID[0] + column as usize])
    }

    #[test]
    fn every_lit_point_finds_its_lights() {
        for camera in cameras() {
            let mut numbers = Numbers(1);
            let lights: Vec<_> = (0..200)
                .map(|index| Light {
                    position: camera.position + numbers.vector(40.0),
                    color: Vec3::ONE,
                    range: 0.1 + numbers.next().powi(3) * 15.0,
                    kind: if index % 2 == 0 {
                        LightKind::Point
                    } else {
                        LightKind::Spot {
                            direction: numbers.vector(1.0),
                            inner_angle: 0.0,
                            outer_angle: 0.05 + numbers.next() * 1.8,
                        }
                    },
                    shadows: false,
                })
                .collect();
            let clusters = assign(&camera, ASPECT, &lights);
            assert!(!clusters.overflow);
            let mut checked = 0;
            for (index, light) in lights.iter().enumerate() {
                let bit = clusters.lights.iter().position(|&light| light == index);
                for _ in 0..1500 {
                    let offset = numbers.vector(2.0 * light.range);
                    let is_lit = match light.kind {
                        LightKind::Point => true,
                        LightKind::Spot {
                            direction,
                            outer_angle,
                            ..
                        } => direction.angle_between(offset) < outer_angle,
                    };
                    if offset.length() >= light.range || !is_lit {
                        continue;
                    }
                    let Some(mask) = mask_at(&clusters, &camera, light.position + offset) else {
                        continue;
                    };
                    checked += 1;
                    let bit = bit.expect("a light in view was left out");
                    assert!(mask[bit / 32] >> (bit % 32) & 1 == 1, "{light:?} {offset}");
                }
            }
            assert!(checked > 5000, "{checked}");
        }
    }

    #[test]
    fn small_lights_take_few_clusters() {
        for camera in cameras() {
            let light = |distance: f32, range| Light {
                position: camera.position + camera.forward() * distance,
                color: Vec3::ONE,
                range,
                kind: LightKind::Point,
                shadows: false,
            };
            // The second one only makes the slices reach far.
            let clusters = assign(&camera, ASPECT, &[light(8.0, 0.3), light(60.0, 1.0)]);
            let touched = clusters.masks.iter().filter(|mask| mask[0] & 1 == 1);
            assert!((1..40).contains(&touched.count()));
        }
    }

    #[test]
    fn lights_that_cannot_be_seen_do_not_count() {
        let camera = cameras()[0];
        let good = Light {
            position: camera.position + camera.forward() * 5.0,
            color: Vec3::ONE,
            range: 1.0,
            kind: LightKind::Point,
            shadows: false,
        };
        let behind = Light {
            position: camera.position - camera.forward() * 5.0,
            ..good
        };
        let to_the_side = Light {
            position: good.position + camera.right() * 50.0,
            ..good
        };
        let aimless = LightKind::Spot {
            direction: Vec3::ZERO,
            inner_angle: 0.1,
            outer_angle: 0.2,
        };
        let mut lights = vec![behind; 300];
        lights.extend([
            to_the_side,
            Light {
                range: f32::INFINITY,
                ..good
            },
            Light { range: 0.0, ..good },
            Light {
                color: Vec3::NAN,
                ..good
            },
            Light {
                position: Vec3::NAN,
                ..good
            },
            Light {
                kind: aimless,
                ..good
            },
            good,
        ]);
        let clusters = assign(&camera, ASPECT, &lights);
        assert_eq!(clusters.lights, [lights.len() - 1]);
        assert!(!clusters.overflow);

        let clusters = assign(&camera, ASPECT, &[good; MAX_LIGHTS + 1]);
        assert_eq!(clusters.lights.len(), MAX_LIGHTS);
        assert!(clusters.overflow);
        let clusters = assign(&camera, ASPECT, &[]);
        assert!(clusters.masks.iter().all(|mask| *mask == Mask::default()));
        assert!(clusters.depth_scale.is_finite() && clusters.depth_offset.is_finite());
    }
}
