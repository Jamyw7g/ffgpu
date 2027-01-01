//! Independent software rasterizer for diagnostics and headless machines.
use super::{
    expr::{Attr, NATTR},
    mesh::Vertex,
    shader::Features,
    *,
};
use glam::Vec2;
use image::Rgba;

#[derive(Debug, Clone)]
pub struct Frame {
    pub color: RgbaImage,
    /// Raw zero-to-one device depth, row major, top left origin, clear value 1.
    pub depth: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PixelDiff {
    pub pixels: usize,
    pub color_mismatches: usize,
    pub depth_mismatches: usize,
    pub max_channel_error: u8,
    pub mean_channel_error: f64,
    pub max_depth_error: f32,
}
impl PixelDiff {
    /// Fixed-function rasterizers differ at edges due to subpixel sample precision.
    pub fn passes(&self) -> bool {
        self.color_mismatches <= self.pixels / 200
            && self.depth_mismatches <= self.pixels / 200
            && self.mean_channel_error <= 1.0
    }
}
impl Frame {
    // Box-filter straight RGBA8 in premultiplied form. Keep the nearest
    // depth-writing sample, including a clear value of 1 for empty pixels.
    pub(super) fn resolve(self, grid: u32) -> Frame {
        if grid == 1 {
            return self;
        }
        let (width, height) = self.color.dimensions();
        let (w, h) = (width / grid, height / grid);
        let mut color = RgbaImage::new(w, h);
        let mut depth = vec![1.0f32; (w * h) as usize];
        let pixels = self.color.as_raw().as_chunks::<4>().0;
        let count = grid * grid;
        for (y, row) in depth.chunks_exact_mut(w as usize).enumerate() {
            for (x, z) in row.iter_mut().enumerate() {
                let mut rgb = [0_u32; 3];
                let mut alpha = 0;
                let origin = (y * width as usize + x) * grid as usize;
                for j in 0..grid as usize {
                    let start = origin + j * width as usize;
                    for index in start..start + grid as usize {
                        let c = pixels[index];
                        let a = u32::from(c[3]);
                        for k in 0..3 {
                            rgb[k] += u32::from(c[k]) * a;
                        }
                        alpha += a;
                        *z = z.min(self.depth[index]);
                    }
                }
                let [r, g, b] = rgb.map(|v| ((v + alpha / 2) / alpha.max(1)) as u8);
                let a = ((alpha + count / 2) / count) as u8;
                color.put_pixel(x as u32, y as u32, Rgba([r, g, b, a]));
            }
        }
        Frame { color, depth }
    }

    pub fn compare(&self, other: &Self) -> Result<PixelDiff> {
        let pixels = self.color.width() as usize * self.color.height() as usize;
        ensure!(
            pixels > 0
                && self.color.dimensions() == other.color.dimensions()
                && self.depth.len() == pixels
                && other.depth.len() == pixels,
            "Color and depth dimensions must match"
        );
        let mut diff = PixelDiff {
            pixels,
            color_mismatches: 0,
            depth_mismatches: 0,
            max_channel_error: 0,
            mean_channel_error: 0.,
            max_depth_error: 0.,
        };
        let mut sum = 0u64;
        for (a, b) in self.color.pixels().zip(other.color.pixels()) {
            let mut error = 0;
            for i in 0..4 {
                let e = a[i].abs_diff(b[i]);
                sum += u64::from(e);
                error = error.max(e);
            }
            diff.max_channel_error = diff.max_channel_error.max(error);
            diff.color_mismatches += usize::from(error > 3);
        }
        diff.mean_channel_error = sum as f64 / (4 * pixels) as f64;
        for (&a, &b) in self.depth.iter().zip(&other.depth) {
            ensure!(
                (0.0..=1.).contains(&a) && (0.0..=1.).contains(&b),
                "Invalid depth value"
            );
            let delta = (a - b).abs();
            diff.depth_mismatches += usize::from(delta > 2e-5);
            diff.max_depth_error = diff.max_depth_error.max(delta);
        }
        Ok(diff)
    }
    /// Stretch visible depth values to grayscale. Near surfaces appear brighter.
    pub fn depth_image(&self) -> RgbaImage {
        let mut lo = 1f32;
        let mut hi = 0f32;
        for &d in &self.depth {
            if d < 1. {
                lo = lo.min(d);
                hi = hi.max(d);
            }
        }
        let mut image = RgbaImage::new(self.color.width(), self.color.height());
        for (p, &d) in image.pixels_mut().zip(&self.depth) {
            let gray = if d >= 1. {
                0
            } else {
                (255. - 220. * ((d - lo) / (hi - lo).max(1e-6))) as u8
            };
            *p = Rgba([gray, gray, gray, 255]);
        }
        image
    }
}

fn rgba(v: Vec4) -> Rgba<u8> {
    Rgba(
        v.to_array()
            .map(|f| (f.clamp(0., 1.) * 255.).round_ties_even() as u8),
    )
}
fn unpack(p: &Rgba<u8>) -> Vec4 {
    Vec4::from_array(p.0.map(|b| b as f32 / 255.))
}
fn unit(v: Vec3) -> Vec3 {
    v / v.length_squared().max(1e-16).sqrt()
}
fn sample(map: &Option<Texture>, uv: Vec2) -> Vec4 {
    let Some(img) = map else {
        return Vec4::ONE;
    };
    let (w, h) = img.dimensions();
    let p = (uv - uv.floor()) * Vec2::new(w as f32, h as f32) - Vec2::splat(0.5);
    let f = p - p.floor();
    let x = (p.x.floor() as i32).rem_euclid(w as i32) as u32;
    let y = (p.y.floor() as i32).rem_euclid(h as i32) as u32;
    let row = |y| unpack(img.get_pixel(x, y)).lerp(unpack(img.get_pixel((x + 1) % w, y)), f.x);
    row(y).lerp(row((y + 1) % h), f.y)
}

#[derive(Copy, Clone)]
struct Vtx {
    clip: Vec4,
    position: Vec3,
    world: Vec3,
    normal: Vec3,
    uv: Vec2,
    color: Vec4,
    tangent: Vec4,
    varying: Vec4,
}
impl Vtx {
    fn lerp(self, b: Self, t: f32) -> Self {
        Self {
            clip: self.clip.lerp(b.clip, t),
            position: self.position.lerp(b.position, t),
            world: self.world.lerp(b.world, t),
            normal: self.normal.lerp(b.normal, t),
            uv: self.uv.lerp(b.uv, t),
            color: self.color.lerp(b.color, t),
            tangent: self.tangent.lerp(b.tangent, t),
            varying: self.varying.lerp(b.varying, t),
        }
    }
    fn screen(&self, size: Vec2) -> Vec2 {
        let pos = self.clip.truncate().truncate() / self.clip.w;
        (pos * Vec2::new(0.5, -0.5) + Vec2::splat(0.5)) * size
    }
}

struct Raster<'a> {
    s: &'a Scene,
    draw: &'a Draw,
    features: Features,
    vp: Mat4,
    mvp: Mat4,
    normals: Mat4,
    scratch: &'a mut [Vec4],
    frame: &'a mut Frame,
}
impl Scene {
    pub fn render_cpu(&self) -> Frame {
        let [w, h] = self.raster_size();
        let mut frame = Frame {
            color: RgbaImage::from_pixel(w, h, rgba(self.clear)),
            depth: vec![1.; (w * h) as usize],
        };
        let mut scratch = vec![Vec4::ZERO; self.graph.nodes.len()];
        let vp = self.camera.matrix(w as f32 / h as f32).unwrap();
        for d in &self.draws {
            let mut raster = Raster {
                s: self,
                draw: d,
                features: Features::new(d, &self.graph),
                vp,
                mvp: vp * d.part.transform,
                normals: d.part.transform.inverse().transpose(),
                scratch: &mut scratch,
                frame: &mut frame,
            };
            let mesh = &d.part.mesh;
            let vertices: Vec<_> = mesh.vertices.iter().map(|v| raster.vertex(v)).collect();
            for indices in mesh.indices.as_chunks::<3>().0 {
                let vertices = indices.map(|i| vertices[i as usize]);
                if vertices.iter().all(|v| v.clip.is_finite()) {
                    raster.clip(vertices);
                }
            }
        }
        frame.resolve(self.grid)
    }
}

impl Raster<'_> {
    fn vertex(&mut self, v: &Vertex) -> Vtx {
        let p = &self.draw.vertex;
        let g = &self.s.graph;
        let mut local = v.p;
        let mut normal = v.n;
        let mut varying = Vec4::ZERO;
        let mut clip = None;
        if !p.ops.is_empty() {
            let mut vars = [Vec4::ZERO; NATTR];
            vars[Attr::Position as usize] = local.extend(0.);
            vars[Attr::Normal as usize] = normal.extend(0.);
            vars[Attr::Uv as usize] = v.uv.extend(0.).extend(0.);
            vars[Attr::Color as usize] = v.color;
            vars[Attr::Eye as usize] = self.s.camera.eye.extend(0.);
            vars[Attr::Time as usize] = Vec4::splat(self.s.time);
            p.eval(g, &vars, &self.mvp, |_| unreachable!(), self.scratch);
            if let Some(id) = p.roots[0] {
                if g.len(id) == 4 {
                    clip = Some(self.scratch[id]);
                } else {
                    local = self.scratch[id].truncate();
                }
            }
            if let Some(id) = p.roots[1] {
                normal = self.scratch[id].truncate();
            }
            if let Some(id) = p.roots[2] {
                for i in 0..g.len(id) {
                    varying[i] = self.scratch[id][i];
                }
            }
        }
        let model = self.draw.part.transform;
        let world = model.transform_point3(local);
        Vtx {
            clip: clip.unwrap_or_else(|| self.vp * world.extend(1.)),
            position: local,
            world,
            normal: unit(self.normals.transform_vector3(normal)),
            uv: v.uv,
            color: v.color,
            tangent: unit(model.transform_vector3(v.tangent.truncate()))
                .extend(v.tangent.w * model.determinant().signum()),
            varying,
        }
    }
    fn fragment(&mut self, v: Vtx, depth: f32) -> Option<Vec4> {
        let s = self.s;
        let m = &self.draw.part.material;
        let p = &self.draw.fragment;
        let color = sample(&m.maps[0], v.uv);
        let alpha = if m.cutoff < 0. {
            1.
        } else {
            color.w * v.color.w * m.color.w
        };
        if alpha < m.cutoff {
            return None;
        }
        let alpha = if m.cutoff > 0. { 1. } else { alpha };
        let mut n = unit(v.normal);
        if self.features.maps[2] {
            let tangent = v.tangent.truncate();
            let t = unit(tangent - n * n.dot(tangent));
            let b = n.cross(t) * v.tangent.w;
            let tn = (sample(&m.maps[2], v.uv).truncate() * 2. - Vec3::ONE)
                * Vec3::new(m.normal_scale, m.normal_scale, 1.);
            n = unit(t * tn.x + b * tn.y + n * tn.z);
        }
        let view = if s.camera.ortho > 0. {
            unit(s.camera.eye - s.camera.target)
        } else {
            unit(s.camera.eye - v.world)
        };
        let linear =
            to_linear(m.color.truncate()) * to_linear(color.truncate()) * v.color.truncate();
        let base = to_srgb(linear);
        let shaded = if self.features.lit {
            self.illuminate(&v, n, view, linear)
        } else {
            base
        };
        let mut out = shaded.extend(alpha);
        if !p.ops.is_empty() {
            let mut vars = [Vec4::ZERO; NATTR];
            vars[Attr::Position as usize] = v.position.extend(0.);
            vars[Attr::Normal as usize] = n.extend(0.);
            vars[Attr::Uv as usize] = v.uv.extend(0.).extend(0.);
            vars[Attr::Color as usize] = v.color;
            vars[Attr::Eye as usize] = s.camera.eye.extend(0.);
            vars[Attr::Time as usize] = Vec4::splat(s.time);
            vars[Attr::World as usize] = v.world.extend(0.);
            vars[Attr::View as usize] = view.extend(0.);
            vars[Attr::Base as usize] = base.extend(0.);
            vars[Attr::Alpha as usize] = Vec4::splat(alpha);
            vars[Attr::Shaded as usize] = shaded.extend(0.);
            vars[Attr::Varying as usize] = v.varying;
            vars[Attr::Depth as usize] = Vec4::splat(depth);
            p.eval(
                &s.graph,
                &vars,
                &self.mvp,
                |uv| sample(&m.maps[0], uv.truncate().truncate()),
                self.scratch,
            );
            if p.roots[1].is_some_and(|id| self.scratch[id].x != 0.) {
                return None;
            }
            if let Some(id) = p.roots[0] {
                out = self.scratch[id];
                if s.graph.len(id) < 4 {
                    out.w = alpha;
                }
            }
        }
        Some(out.clamp(Vec4::ZERO, Vec4::ONE))
    }
    fn illuminate(&self, v: &Vtx, n: Vec3, view: Vec3, linear: Vec3) -> Vec3 {
        use std::f32::consts::PI;
        let m = &self.draw.part.material;
        let mr = sample(&m.maps[1], v.uv);
        let metal = m.metal * mr.z;
        let rough = (m.rough * mr.y).clamp(0.09, 1.);
        let ao = 1. + (sample(&m.maps[4], v.uv).x - 1.) * m.occlusion;
        let emission = m.emission * to_linear(sample(&m.maps[3], v.uv).truncate());
        let a2 = rough * rough * rough * rough;
        let k = (rough + 1.) * (rough + 1.) * 0.125;
        let nv = n.dot(view).clamp(0.0001, 1.);
        let f0 = Vec3::splat(0.04).lerp(linear, metal);
        let fresnel = |c: f32| {
            let t = (1. - c).clamp(0., 1.);
            f0 + (Vec3::ONE - f0) * (t * t * t * t * t)
        };
        let diffuse = linear * (1. - metal);
        let sky = 0.8 + 0.2 * n.y;
        let env = 0.8 + 0.6 * (2. * n.dot(view) * n.y - view.y) * (1. - rough);
        let mut result = emission + self.s.ambient * ao * (diffuse * sky + fresnel(nv) * env);
        for light in &self.s.lights {
            let delta = if light.point {
                light.vector - v.world
            } else {
                light.vector
            };
            let l = unit(delta);
            let intensity = light.radiance / delta.length_squared().max(0.0001);
            let nl = n.dot(l).max(0.);
            let h = unit(view + l);
            let nh = n.dot(h).clamp(0., 1.);
            let denom = nh * nh * (a2 - 1.) + 1.;
            let distribution = a2 / (PI * denom * denom);
            let visibility = 0.25 / ((nv * (1. - k) + k) * (nl * (1. - k) + k));
            let f = fresnel(view.dot(h));
            let spec = distribution * visibility * f;
            let lambert = (Vec3::ONE - f) * diffuse / PI;
            result += (lambert + spec) * intensity * nl;
        }
        to_srgb(result)
    }

    // Sutherland–Hodgman in homogeneous coordinates, before perspective divide.
    fn clip(&mut self, tri: [Vtx; 3]) {
        const PLANES: [Vec4; 6] = [
            Vec4::new(1., 0., 0., 1.),
            Vec4::new(-1., 0., 0., 1.),
            Vec4::new(0., 1., 0., 1.),
            Vec4::new(0., -1., 0., 1.),
            Vec4::new(0., 0., 1., 0.),
            Vec4::new(0., 0., -1., 1.),
        ];
        let mut clipped = false;
        for plane in PLANES {
            let inside = tri.map(|v| plane.dot(v.clip) >= 0.);
            if !inside.iter().any(|v| *v) {
                return;
            }
            clipped |= inside.contains(&false);
        }
        if !clipped {
            self.triangle(tri);
            return;
        }
        let mut poly = tri.to_vec();
        let mut next = Vec::with_capacity(10);
        for plane in PLANES {
            next.clear();
            let mut a = *poly.last().unwrap();
            let mut da = plane.dot(a.clip);
            for &b in &poly {
                let db = plane.dot(b.clip);
                if (da >= 0.) != (db >= 0.) {
                    next.push(a.lerp(b, da / (da - db)));
                }
                if db >= 0. {
                    next.push(b);
                }
                a = b;
                da = db;
            }
            if next.len() < 3 {
                return;
            }
            std::mem::swap(&mut poly, &mut next);
        }
        for i in 2..poly.len() {
            self.triangle([poly[0], poly[i - 1], poly[i]]);
        }
    }
    fn triangle(&mut self, mut tri: [Vtx; 3]) {
        if tri.iter().any(|v| v.clip.w <= 0.) {
            return;
        }
        let [w, h] = self.s.raster_size();
        let size = Vec2::new(w as f32, h as f32);
        let mut pts = tri.map(|v| v.screen(size));
        let area = (pts[1] - pts[0]).perp_dot(pts[2] - pts[0]);
        if area.abs() < 1e-8 {
            return;
        }
        if area < 0. {
            pts.swap(1, 2);
            tri.swap(1, 2);
        }
        let [a, b, c] = tri;
        let [p, q, r] = pts;
        let lo = p.min(q).min(r).floor().max(Vec2::ZERO);
        let hi = p.max(q).max(r).ceil().min(size);
        let edges = [r - q, p - r, q - p];
        let inclusive = edges.map(|e| e.y < 0. || (e.y == 0. && e.x > 0.));
        let inv_w = Vec3::new(1. / a.clip.w, 1. / b.clip.w, 1. / c.clip.w);
        let ndc_z = Vec3::new(a.clip.z, b.clip.z, c.clip.z) * inv_w;
        for y in lo.y as u32..hi.y as u32 {
            for x in lo.x as u32..hi.x as u32 {
                let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let e = Vec3::new(
                    edges[0].perp_dot(pt - q),
                    edges[1].perp_dot(pt - r),
                    edges[2].perp_dot(pt - p),
                );
                if (0..3).any(|i| e[i] < 0. || (e[i] == 0. && !inclusive[i])) {
                    continue;
                }
                let weights = e / e.element_sum();
                let z =
                    (ndc_z.x + weights.y * (ndc_z.y - ndc_z.x) + weights.z * (ndc_z.z - ndc_z.x))
                        .clamp(0., 1.);
                let offset = (y * w + x) as usize;
                if self.s.depth && z >= self.frame.depth[offset] {
                    continue;
                }
                let perspective = weights * inv_w;
                let [_, v, t] = (perspective / perspective.element_sum()).to_array();
                macro_rules! interp {
                    ($field:ident) => {
                        a.$field + (b.$field - a.$field) * v + (c.$field - a.$field) * t
                    };
                }
                let pixel = Vtx {
                    clip: Vec4::ZERO,
                    position: interp!(position),
                    world: interp!(world),
                    normal: interp!(normal),
                    uv: interp!(uv),
                    color: interp!(color),
                    tangent: interp!(tangent),
                    varying: interp!(varying),
                };
                let Some(mut src) = self.fragment(pixel, z) else {
                    continue;
                };
                if self.draw.part.material.blend {
                    let dst = unpack(self.frame.color.get_pixel(x, y));
                    src = (src.truncate() * src.w).extend(src.w) + dst * (1. - src.w);
                }
                self.frame.color.put_pixel(x, y, rgba(src));
                if self.s.depth && self.draw.write_depth {
                    self.frame.depth[offset] = z;
                }
            }
        }
    }
}
