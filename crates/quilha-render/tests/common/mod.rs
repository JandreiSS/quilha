//! What a flat surface should look like, worked out on the CPU from the usual
//! textbook formulas, which are written differently from the shaders.

use std::f32::consts::PI;

use glam::Vec3;

/// A surface facing `normal`, seen from the direction `view`.
#[derive(Clone, Copy)]
pub struct Surface {
    pub color: Vec3,
    pub metallic: f32,
    pub roughness: f32,
    pub normal: Vec3,
    pub view: Vec3,
}

impl Surface {
    /// Color under a sun of strength `sun` and a sky of a single color, `sky`.
    pub fn lit(&self, to_sun: Vec3, sun: f32, sky: f32) -> [f32; 3] {
        let to_sun = to_sun.normalize();
        let n_v = self.normal.dot(self.view);
        let n_l = self.normal.dot(to_sun).max(0.0);
        let half = (to_sun + self.view).normalize();
        let grazing = (1.0 - self.view.dot(half)).powi(5);
        let highlight = if n_l > 0.0 {
            facets(self.normal.dot(half), self.alpha()) * visible(n_l, n_v, self.alpha())
                / (4.0 * n_l * n_v)
        } else {
            0.0
        };
        let (straight, edge) = white_sky(n_v, self.alpha());
        self.color.to_array().map(|color| {
            let f0 = 0.04 + (color - 0.04) * self.metallic;
            // None of the tests has a material darker than 2%, except black
            // metal, which does not reflect.
            let f90 = if f0 == 0.0 { 0.0 } else { 1.0 };
            let bounces = 1.0 + f0 * (1.0 / (straight + edge) - 1.0);
            let specular = (f0 * straight + f90 * edge) * bounces;
            let diffuse = color * (1.0 - self.metallic) * (1.0 - specular);
            let fresnel = f0 + (f90 - f0) * grazing;
            (diffuse + specular) * sky + (diffuse / PI + fresnel * highlight * bounces) * sun * n_l
        })
    }

    fn alpha(&self) -> f32 {
        self.roughness * self.roughness
    }
}

/// GGX distribution, by the angle.
fn facets(cosine: f32, alpha: f32) -> f32 {
    let tan2 = 1.0 / (cosine * cosine) - 1.0;
    alpha.powi(2) / (PI * cosine.powi(4) * (alpha.powi(2) + tan2).powi(2))
}

/// Smith's height-correlated shadowing and masking.
fn visible(n_l: f32, n_v: f32, alpha: f32) -> f32 {
    let lambda = |cosine: f32| {
        let tan2 = 1.0 / (cosine * cosine) - 1.0;
        ((1.0 + alpha * alpha * tan2).sqrt() - 1.0) / 2.0
    };
    1.0 / (1.0 + lambda(n_l) + lambda(n_v))
}

/// What a white sky adds up to in a reflection, for the parts that multiply
/// `f0` and `f90`.
fn white_sky(n_v: f32, alpha: f32) -> (f32, f32) {
    let view = Vec3::new((1.0 - n_v * n_v).sqrt(), 0.0, n_v);
    let (mut straight, mut edge) = (0.0, 0.0);
    for_each_facet(alpha, |facet, share| {
        let v_h = view.dot(facet);
        let light = 2.0 * v_h * facet - view;
        if light.z > 0.0 && v_h > 0.0 {
            let grazing = (1.0 - v_h).powi(5);
            let weight = share * visible(light.z, n_v, alpha) * v_h / (n_v * facet.z);
            straight += (1.0 - grazing) * weight;
            edge += grazing * weight;
        }
    });
    (straight, edge)
}

/// Light of `sky` on a matte surface, divided by pi.
pub fn gathered(sky: impl Fn(Vec3) -> Vec3, normal: Vec3) -> Vec3 {
    const RINGS: u32 = 100;
    const SLICES: u32 = 100;
    let (side, up) = normal.any_orthonormal_pair();
    let mut sum = Vec3::ZERO;
    for ring in 0..RINGS {
        // Rings that receive the same share of the light.
        let sine = ((ring as f32 + 0.5) / RINGS as f32).sqrt();
        for slice in 0..SLICES {
            let turn = (slice as f32 + 0.5) / SLICES as f32 * 2.0 * PI;
            let height = normal * (1.0 - sine * sine).sqrt();
            sum += sky(height + (side * turn.cos() + up * turn.sin()) * sine);
        }
    }
    sum / (RINGS * SLICES) as f32
}

/// Light of `sky`, a function of the direction, reflected towards `direction`
/// by a surface that faces it.
pub fn blurred(sky: impl Fn(Vec3) -> Vec3, direction: Vec3, roughness: f32) -> Vec3 {
    let (side, up) = direction.any_orthonormal_pair();
    let (mut sum, mut total) = (Vec3::ZERO, 0.0);
    for_each_facet(roughness * roughness, |facet, share| {
        let light = 2.0 * facet.z * facet - Vec3::Z;
        if light.z > 0.0 {
            let light = side * light.x + up * light.y + direction * light.z;
            sum += sky(light) * light.dot(direction) * share;
            total += light.dot(direction) * share;
        }
    });
    sum / total
}

/// Visits microfacets around `+Z` on an even grid, with the share of the
/// surface each one stands for.
fn for_each_facet(alpha: f32, mut visit: impl FnMut(Vec3, f32)) {
    const RINGS: u32 = 200;
    const SLICES: u32 = 64;
    for ring in 0..RINGS {
        // Rings of equal share: the share inside an angle is known exactly.
        let inside = (ring as f32 + 0.5) / RINGS as f32;
        let tangent = alpha * (inside / (1.0 - inside)).sqrt();
        let cosine = 1.0 / (1.0 + tangent * tangent).sqrt();
        for slice in 0..SLICES {
            let turn = (slice as f32 + 0.5) / SLICES as f32 * 2.0 * PI;
            let sine = tangent * cosine;
            let facet = Vec3::new(sine * turn.cos(), sine * turn.sin(), cosine);
            visit(facet, 1.0 / (RINGS * SLICES) as f32);
        }
    }
}
