//! Contact math for a posed, indexed surface. Caller supplies current vertices
//! and the decoration UV channel. Never infer either from a joint position.
use crate::math::Vec3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SurfaceId {
    pub actor: u64,
    pub drawable: u64,
    pub part: u32,
    pub topology_generation: u64,
}

pub struct Frame<'a> {
    pub id: SurfaceId,
    pub points: &'a [Vec3],
    pub uv: &'a [[f32; 2]],
    pub triangles: &'a [[u32; 3]],
}

#[derive(Clone, Copy)]
pub struct Contact {
    id: SurfaceId,
    pub face: usize,
    pub indices: [u32; 3],
    weights: [f32; 3],
    pub fraction: f32,
}

fn finite(p: Vec3) -> bool {
    p.len_sq().is_finite()
}

// Thin faces can lose most significant digits in a single-precision determinant.
fn triple(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let wide = |p: Vec3| [p.x as f64, p.y as f64, p.z as f64];
    let [x, y, z] = wide(a);
    let [i, j, k] = wide(b);
    let [u, v, w] = wide(c);
    x * (j * w - k * v) + y * (k * u - i * w) + z * (i * v - j * u)
}

impl Frame<'_> {
    fn triangle(&self, [i, j, k]: [u32; 3]) -> Option<[Vec3; 3]> {
        let p = [
            *self.points.get(i as usize)?,
            *self.points.get(j as usize)?,
            *self.points.get(k as usize)?,
        ];
        p.iter().copied().all(finite).then_some(p)
    }

    /// First two-sided intersection on the motion segment, never past its end.
    pub fn intersect(&self, start: Vec3, end: Vec3) -> Option<Contact> {
        let ray = end.sub(start);
        if !finite(ray) || ray.len_sq() == 0.0 {
            return None;
        }
        let mut nearest = f64::INFINITY;
        let mut result = None;
        for (face, &indices) in self.triangles.iter().enumerate() {
            let Some([a, b, c]) = self.triangle(indices) else {
                continue;
            };
            // Reject triangles outside the segment bounds before the determinant.
            if (a.x.max(b.x).max(c.x) < start.x.min(end.x))
                || (a.x.min(b.x).min(c.x) > start.x.max(end.x))
                || (a.y.max(b.y).max(c.y) < start.y.min(end.y))
                || (a.y.min(b.y).min(c.y) > start.y.max(end.y))
                || (a.z.max(b.z).max(c.z) < start.z.min(end.z))
                || (a.z.min(b.z).min(c.z) > start.z.max(end.z))
            {
                continue;
            }
            let e = b.sub(a);
            let f = c.sub(a);
            let det = triple(e, ray, f);
            let area_sq = e.cross(f).len_sq();
            if area_sq <= 1e-20 || det.abs() <= 1e-6 * (area_sq as f64 * ray.len_sq() as f64).sqrt()
            {
                continue;
            }
            let s = start.sub(a);
            let u = triple(s, ray, f) / det;
            let v = triple(ray, s, e) / det;
            let t = triple(f, s, e) / det;
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&t) && t < nearest {
                nearest = t;
                result = Some(Contact {
                    id: self.id,
                    face,
                    indices,
                    weights: [1.0 - u - v, u, v].map(|x| x as f32),
                    fraction: t as f32,
                });
            }
        }
        result
    }
}

impl Contact {
    /// Re-evaluate the original material point even if the triangle stretches.
    /// Discard on actor, part, LOD or index changes.
    pub fn sample(&self, frame: &Frame) -> Option<(Vec3, [f32; 2])> {
        if self.id != frame.id || *frame.triangles.get(self.face)? != self.indices {
            return None;
        }
        let [a, b, c] = frame.triangle(self.indices)?;
        if b.sub(a).cross(c.sub(a)).len_sq() <= 1e-20 {
            return None;
        }
        let [_, u, v] = self.weights;
        let point = a.add(b.sub(a).scale(u)).add(c.sub(a).scale(v));
        let mut uv = [0.0; 2];
        for (i, w) in self.indices.into_iter().zip(self.weights) {
            let t = frame.uv.get(i as usize)?;
            for k in 0..2 {
                uv[k] += w * t[k];
            }
        }
        (finite(point) && uv.iter().all(|v| v.is_finite())).then_some((point, uv))
    }
}

/// Row-vector projective transform used by the record and layer in PS_BakeDecorations.
#[allow(dead_code)]
pub fn map_uv([u, v]: [f32; 2], m: [[f32; 3]; 3]) -> Option<[f32; 2]> {
    let dot = |k: usize| u * m[0][k] + v * m[1][k] + m[2][k];
    let w = dot(2);
    if !w.is_finite() || w.abs() < 1e-8 {
        return None;
    }
    let p = [dot(0) / w, dot(1) / w];
    p.iter().all(|x| x.is_finite()).then_some(p)
}
