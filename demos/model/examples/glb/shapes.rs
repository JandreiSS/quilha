//! Boxes, lathes and tubes.

use std::f32::consts::{PI, TAU};

use quilha_engine::glam::{Mat3, Mat4, Quat, Vec2, Vec3};

use super::Surface;

impl Surface {
    pub fn append(&mut self, other: Self) {
        let base = self.positions.len() as u16;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.uvs.extend(other.uvs);
        self.indices
            .extend(other.indices.into_iter().map(|index| base + index));
    }

    /// Moves and turns; `matrix` may not mirror or change the proportions.
    pub fn transform(&mut self, matrix: Mat4) {
        for position in &mut self.positions {
            *position = matrix.transform_point3(*position);
        }
        for normal in &mut self.normals {
            *normal = matrix.transform_vector3(*normal).normalize_or(Vec3::Y);
        }
    }

    /// Works out the normals again, joining vertices at the same place.
    pub fn smooth(&mut self) {
        let mut sums = std::collections::HashMap::new();
        let place = |p: Vec3| (p * 1e5).round().as_ivec3();
        for triangle in self.indices.as_chunks::<3>().0 {
            let area = self.area(*triangle);
            for &index in triangle {
                *sums
                    .entry(place(self.positions[usize::from(index)]))
                    .or_insert(Vec3::ZERO) += area;
            }
        }
        for (normal, position) in self.normals.iter_mut().zip(&self.positions) {
            if let Some(sum) = sums.get(&place(*position)) {
                *normal = sum.normalize_or(*normal);
            }
        }
    }

    /// A box with sharp edges. The texture covers `tile` meters and its `u`
    /// follows `along`, on the faces that contain it.
    pub fn block(size: Vec3, tile: Vec2, along: Vec3) -> Self {
        let mut surface = Self::default();
        for axis in Vec3::AXES {
            for normal in [axis, -axis] {
                let u = if normal.dot(along).abs() > 0.5 {
                    along.any_orthonormal_vector().abs()
                } else {
                    along
                };
                let v = normal.cross(u);
                let half = |direction: Vec3| direction * size * 0.5;
                let corners = [-u - v, u - v, u + v, v - u].map(|corner| half(normal + corner));
                let first = surface.uvs.len();
                surface.quad(corners, [normal; 4]);
                for (uv, corner) in surface.uvs[first..].iter_mut().zip(corners) {
                    *uv = Vec2::new(corner.dot(u), -corner.dot(v)) / tile;
                }
            }
        }
        surface
    }

    /// A box with round edges. Its texture covers `tile` meters, with `u` along
    /// the longest side.
    pub fn rounded(size: Vec3, radius: f32, steps: u16, tile: f32) -> Self {
        let mut surface = Self::default();
        let inner = size * 0.5 - radius;
        let longest = if size.x >= size.y && size.x >= size.z {
            Vec3::X
        } else if size.y >= size.z {
            Vec3::Y
        } else {
            Vec3::Z
        };
        // Vertices along a side: a quarter turn at each end and, on cushions,
        // some between them.
        let middle = steps / 2;
        let cells = steps * 2 + middle + 1;
        let place = |t: f32, inner: f32| {
            let cell = (t * f32::from(cells)).round() as u16;
            let turn = |i: u16| (f32::from(i) / f32::from(steps) * PI * 0.25).tan() * radius;
            if cell <= steps {
                -inner - turn(steps - cell)
            } else if cell >= cells - steps {
                inner + turn(cell - (cells - steps))
            } else {
                inner * (2.0 * f32::from(cell - steps) / f32::from(middle + 1) - 1.0)
            }
        };
        for axis in Vec3::AXES {
            for normal in [axis, -axis] {
                let u = normal.any_orthonormal_vector();
                let v = normal.cross(u);
                let mut round = Vec::new();
                let mut face = Self::grid(cells, cells, |s, t| {
                    let on_face = u * place(s, inner.dot(u.abs()))
                        + v * place(t, inner.dot(v.abs()))
                        + normal * size.dot(normal.abs()) * 0.5;
                    let core = on_face.clamp(-inner, inner);
                    let position = core + (on_face - core).normalize_or(normal) * radius;
                    let across = normal.cross(longest);
                    let (a, b) = if across.length_squared() < 0.5 {
                        (u, v)
                    } else {
                        (longest, across)
                    };
                    (
                        position,
                        Vec2::new(position.dot(a), -position.dot(b)) / tile,
                    )
                });
                for position in &face.positions {
                    let core = position.clamp(-inner, inner);
                    round.push((*position - core).normalize_or(normal));
                }
                face.normals = round;
                surface.append(face);
            }
        }
        surface
    }

    pub fn sphere(radius: f32) -> Self {
        let mut surface = Self::grid(64, 32, |s, t| {
            let (sin, cos) = (s * TAU).sin_cos();
            let (up, level) = ((t - 0.5) * PI).sin_cos();
            (
                Vec3::new(sin * level, up, cos * level) * radius,
                Vec2::new(s, 1.0 - t),
            )
        });
        for (normal, position) in surface.normals.iter_mut().zip(&surface.positions) {
            *normal = position.normalize_or(Vec3::Y);
        }
        surface
    }

    /// Turns a line of `(radius, height)` around `+Y`. Going up along the line,
    /// the outside is away from the axis. Corners of more than 40 degrees stay
    /// sharp.
    pub fn lathe(profile: &[(f32, f32)], sides: u16) -> Self {
        let mut surface = Self::default();
        let points: Vec<Vec2> = profile.iter().map(|&point| point.into()).collect();
        let normals: Vec<Vec2> = points
            .windows(2)
            .map(|pair| {
                let along = (pair[1] - pair[0]).normalize_or(Vec2::Y);
                Vec2::new(along.y, -along.x)
            })
            .collect();
        for (index, pair) in points.windows(2).enumerate() {
            let own = normals[index];
            let shared = |other: Option<&Vec2>| match other {
                Some(other) if own.dot(*other) > 40_f32.to_radians().cos() => {
                    (own + *other).normalize()
                }
                _ => own,
            };
            let ends = [
                shared(index.checked_sub(1).map(|before| &normals[before])),
                shared(normals.get(index + 1)),
            ];
            let around = |point: Vec2, turn: f32| {
                let (sin, cos) = turn.sin_cos();
                Vec3::new(sin * point.x, point.y, cos * point.x)
            };
            let mut ring = Self::grid(sides, 1, |s, t| {
                let point = if t < 0.5 { pair[0] } else { pair[1] };
                (around(point, s * TAU), Vec2::new(s * 4.0, -point.y * 4.0))
            });
            ring.normals = [0, 1]
                .into_iter()
                .flat_map(|end| (0..=sides).map(move |side| (end, side)))
                .map(|(end, side)| around(ends[end], f32::from(side) / f32::from(sides) * TAU))
                .collect();
            surface.append(ring);
        }
        surface
    }

    /// A round bar along `path`, open at the ends.
    pub fn tube(path: &[Vec3], radius: f32, sides: u16) -> Self {
        let along = |i: usize| {
            let after = path[(i + 1).min(path.len() - 1)];
            (after - path[i.saturating_sub(1)]).normalize_or(Vec3::Y)
        };
        let axis = along(0);
        let mut turned = Mat3::from_cols(axis.any_orthonormal_vector(), axis, Vec3::ZERO);
        turned.z_axis = turned.x_axis.cross(axis);
        let mut frames = Vec::with_capacity(path.len());
        for i in 0..path.len() {
            // The least turn from one point to the next, so that it does not twist.
            let turn = Quat::from_rotation_arc(turned.y_axis, along(i));
            turned = Mat3::from_quat(turn) * turned;
            frames.push(turned);
        }
        let rows = (path.len() - 1) as u16;
        Self::grid(sides, rows, |s, t| {
            let i = (t * f32::from(rows)).round() as usize;
            let (sin, cos) = (s * TAU).sin_cos();
            let out = frames[i].x_axis * cos - frames[i].z_axis * sin;
            (path[i] + out * radius, Vec2::new(s, t))
        })
    }
}

/// More points between those of `line`, on a curve through all of them.
pub fn smooth_profile(line: &[(f32, f32)]) -> Vec<(f32, f32)> {
    const STEPS: usize = 4;
    let point = |i: isize| -> Vec2 { line[i.clamp(0, line.len() as isize - 1) as usize].into() };
    let mut curve = Vec::new();
    for i in 0..line.len() as isize - 1 {
        let [a, b, c, d] = [point(i - 1), point(i), point(i + 1), point(i + 2)];
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
            let smooth = (b * 2.0
                + (c - a) * t
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
                + (b * 3.0 - a - c * 3.0 + d) * t * t * t)
                * 0.5;
            curve.push((smooth.x.max(0.0), smooth.y));
        }
    }
    curve.extend(line.last());
    curve
}
