use super::{MAX_INDICES, MAX_VERTICES};
use anyhow::{Result, ensure};
use glam::{Vec2, Vec3, Vec4};
use std::f32::consts::{PI, TAU};

/// 64-byte interleaved layout shared by all five graphics APIs.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Vertex {
    pub p: Vec3,
    pub n: Vec3,
    pub uv: Vec2,
    pub color: Vec4,
    pub tangent: Vec4,
}
impl Vertex {
    pub fn new(p: Vec3, n: Vec3, uv: Vec2) -> Self {
        Self {
            p,
            n,
            uv,
            color: Vec4::ONE,
            tangent: Vec4::ZERO,
        }
    }
}

#[derive(Debug)]
pub(super) struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub center: Vec3,
}
impl Mesh {
    pub fn new(mut vertices: Vec<Vertex>, indices: Vec<u32>) -> Result<Self> {
        ensure!(
            !vertices.is_empty()
                && vertices.len() <= MAX_VERTICES
                && !indices.is_empty()
                && indices.len() <= MAX_INDICES
                && indices.len().is_multiple_of(3),
            "Mesh is empty, exceeds limits or contains an incomplete triangle"
        );
        ensure!(
            indices.iter().all(|&i| (i as usize) < vertices.len()),
            "Mesh index is out of bounds"
        );
        ensure!(
            vertices.iter().all(|v| v.p.is_finite()
                && v.n.is_finite()
                && v.uv.is_finite()
                && v.color.is_finite()
                && v.tangent.is_finite()),
            "Mesh contains non-finite data"
        );
        let mut normals = vec![Vec3::ZERO; vertices.len()];
        let mut tangents = vec![Vec3::ZERO; vertices.len()];
        let mut binormals = vec![Vec3::ZERO; vertices.len()];
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| vertices[i as usize]);
            let (e1, e2) = (b.p - a.p, c.p - a.p);
            let (t1, t2) = (b.uv - a.uv, c.uv - a.uv);
            let face = e1.cross(e2);
            let det = t1.perp_dot(t2);
            for &i in tri {
                let j = i as usize;
                normals[j] += face;
                if det.abs() > 1e-9 {
                    tangents[j] += (e1 * t2.y - e2 * t1.y) / det;
                    binormals[j] += (e2 * t1.x - e1 * t2.x) / det;
                }
            }
        }
        let mut lo = vertices[0].p;
        let mut hi = lo;
        for (i, v) in vertices.iter_mut().enumerate() {
            lo = lo.min(v.p);
            hi = hi.max(v.p);
            let n = v.n.normalize_or(normals[i].normalize_or(Vec3::Y));
            let from_file = v.tangent.w != 0.;
            let t = if from_file {
                v.tangent.truncate()
            } else {
                tangents[i]
            };
            let tangent = (t - n * t.dot(n)).normalize_or(n.any_orthonormal_vector());
            let sign = if from_file {
                v.tangent.w.signum()
            } else if n.cross(tangent).dot(binormals[i]) < 0. {
                -1.
            } else {
                1.
            };
            v.n = n;
            v.tangent = tangent.extend(sign);
        }
        Ok(Self {
            vertices,
            indices,
            center: (lo + hi) * 0.5,
        })
    }
}

#[derive(Default)]
struct Surface {
    v: Vec<Vertex>,
    i: Vec<u32>,
}
impl Surface {
    fn grid(&mut self, cols: u32, rows: u32, vertex: impl Fn(f32, f32) -> Vertex) {
        let start = self.v.len() as u32;
        for y in 0..=rows {
            for x in 0..=cols {
                self.v
                    .push(vertex(x as f32 / cols as f32, y as f32 / rows as f32));
            }
        }
        for y in 0..rows {
            for x in 0..cols {
                let a = start + y * (cols + 1) + x;
                let b = a + 1;
                let c = a + cols + 1;
                for [a, mut b, mut c] in [[a, b, c], [b, c + 1, c]] {
                    let [p, q, r] = [a, b, c].map(|j| self.v[j as usize]);
                    let n = (q.p - p.p).cross(r.p - p.p);
                    if n.length_squared() <= 1e-20 {
                        continue;
                    }
                    if n.dot(p.n + q.n + r.n) < 0. {
                        std::mem::swap(&mut b, &mut c);
                    }
                    self.i.extend([a, b, c]);
                }
            }
        }
    }
    fn finish(self) -> Result<Mesh> {
        Mesh::new(self.v, self.i)
    }
}

pub(super) fn sphere(radius: f32, segments: u32) -> Result<Mesh> {
    let mut s = Surface::default();
    s.grid(segments, segments / 2, |u, v| {
        let (sy, cy) = (v * PI).sin_cos();
        let (sx, cx) = ((u - 0.5) * TAU).sin_cos();
        let n = Vec3::new(sx * sy, cy, cx * sy);
        Vertex::new(n * radius, n, Vec2::new(u, v))
    });
    s.finish()
}
pub(super) fn torus(radius: f32, tube: f32, segments: u32) -> Result<Mesh> {
    let mut s = Surface::default();
    s.grid(segments, (segments / 3).max(8), |u, v| {
        let (a, b) = (TAU * u).sin_cos();
        let (c, d) = (TAU * v).sin_cos();
        let radial = Vec3::new(a, 0., b);
        let n = radial * d + Vec3::Y * c;
        Vertex::new(radial * radius + n * tube, n, Vec2::new(u, v))
    });
    s.finish()
}
pub(super) fn plane(size: f32, segments: u32) -> Result<Mesh> {
    let mut s = Surface::default();
    s.grid(segments, segments, |u, v| {
        Vertex::new(
            Vec3::new(u - 0.5, 0., v - 0.5) * size,
            Vec3::Y,
            Vec2::new(u, v),
        )
    });
    s.finish()
}
pub(super) fn cube(size: f32, bevel: f32, segments: u32) -> Result<Mesh> {
    let mut s = Surface::default();
    let half = size * 0.5;
    ensure!(
        bevel >= 0. && bevel < half,
        "bevel must be nonnegative and less than half the edge length"
    );
    for (n, right, up) in [
        (Vec3::Z, Vec3::X, Vec3::Y),
        (-Vec3::Z, -Vec3::X, Vec3::Y),
        (Vec3::X, -Vec3::Z, Vec3::Y),
        (-Vec3::X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, -Vec3::Z),
        (-Vec3::Y, Vec3::X, Vec3::Z),
    ] {
        // Concentrate subdivisions along rounded edges, leaving one large center quad.
        let slices = if bevel == 0. {
            segments
        } else {
            2 * segments + 1
        };
        let coordinate = |f: f32| {
            if bevel == 0. {
                return (f - 0.5) * size;
            }
            let k = f * slices as f32;
            if f < 0.5 {
                -half + k * bevel / segments as f32
            } else {
                half - (slices as f32 - k) * bevel / segments as f32
            }
        };
        s.grid(slices, slices, |u, v| {
            let (a, b) = (coordinate(u), coordinate(v));
            let p = n * half + right * a - up * b;
            let bound = Vec3::splat(half - bevel);
            let nearest = p.clamp(-bound, bound);
            let normal = (p - nearest).normalize_or(n);
            Vertex::new(
                nearest + normal * bevel,
                normal,
                Vec2::new(a / size + 0.5, b / size + 0.5),
            )
        });
    }
    s.finish()
}

pub(super) fn cylinder(bottom: f32, top: f32, height: f32, segments: u32) -> Result<Mesh> {
    let mut s = Surface::default();
    let radial = |u: f32| {
        let (x, z) = (u * TAU).sin_cos();
        Vec3::new(x, 0., z)
    };
    s.grid(segments, 1, |u, v| {
        let dir = radial(u);
        let p = dir * (top + (bottom - top) * v) + Vec3::Y * ((0.5 - v) * height);
        let normal = (dir * height + Vec3::Y * (bottom - top)).normalize();
        Vertex::new(p, normal, Vec2::new(u, v))
    });
    for (r, sign) in [(bottom, -1.), (top, 1.)] {
        if r <= 0. {
            continue;
        }
        s.grid(segments, 1, |u, v| {
            let q = radial(u) * v;
            Vertex::new(
                q * r + Vec3::Y * sign * height * 0.5,
                Vec3::Y * sign,
                Vec2::new(q.x, sign * q.z) * 0.5 + 0.5,
            )
        });
    }
    s.finish()
}

pub(super) fn triangle(a: Vec3, b: Vec3, c: Vec3) -> Result<Mesh> {
    let n = (b - a).cross(c - a);
    ensure!(
        n.length_squared() > 1e-15,
        "Triangle vertices must not be collinear"
    );
    Mesh::new(
        vec![
            Vertex::new(a, n, Vec2::Y),
            Vertex::new(b, n, Vec2::ONE),
            Vertex::new(c, n, Vec2::new(0.5, 0.)),
        ],
        vec![0, 1, 2],
    )
}
