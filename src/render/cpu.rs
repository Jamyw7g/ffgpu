//! CPU reference for the exact same graph, independent of shader generation.
use super::{Picture, RgbaImage};
use crate::{
    cpu::{binary, unary},
    ir::*,
};
use anyhow::Result;
use std::{array::from_fn, thread};

type Rgba = [f32; 4];

fn texel(image: &RgbaImage, x: i32, y: i32) -> Rgba {
    let x = x.clamp(0, image.width() as i32 - 1) as u32;
    let y = y.clamp(0, image.height() as i32 - 1) as u32;
    image.get_pixel(x, y).0.map(|v| v as f32 / 255.)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn sample(image: &RgbaImage, u: f32, v: f32) -> Rgba {
    let coord = |uv: f32, n: u32| {
        let p = (uv * n as f32 - 0.5).clamp(0., (n - 1) as f32);
        (p as i32, p - p.floor())
    };
    let (i, x) = coord(u, image.width());
    let (j, y) = coord(v, image.height());
    let premul = |[r, g, b, a]: Rgba| [r * a, g * a, b * a, a];
    let c00 = premul(texel(image, i, j));
    let c01 = premul(texel(image, i, j + 1));
    let c10 = premul(texel(image, i + 1, j));
    let c11 = premul(texel(image, i + 1, j + 1));
    let [r, g, b, a]: Rgba = from_fn(|k| lerp(lerp(c00[k], c10[k], x), lerp(c01[k], c11[k], x), y));
    let d = a.max(1e-8);
    [r / d, g / d, b / d, a]
}

// Integer lattice values, interpolated smoothly. Keep the 24 high bits.
fn noise(x: f32, y: f32) -> f32 {
    let lattice = |i: u32, j: u32| {
        let n = i.wrapping_mul(1597334677) ^ j.wrapping_mul(3812015801);
        let n = (n ^ (n >> 16)).wrapping_mul(2246822519);
        let n = (n ^ (n >> 13)).wrapping_mul(3266489917);
        ((n ^ (n >> 16)) >> 8) as f32 * (1. / 16777216.)
    };
    let coord = |v: f32| {
        let p = v.clamp(-16777216., 16777216.);
        let i = p.floor();
        let t = p - i;
        (i as i32 as u32, t * t * (3. - 2. * t))
    };
    let (i, u) = coord(x);
    let (j, v) = coord(y);
    let row = |y| lerp(lattice(i, y), lattice(i.wrapping_add(1), y), u);
    lerp(row(j), row(j.wrapping_add(1)), v)
}

impl Picture {
    pub fn render_cpu(&self, images: &[RgbaImage]) -> Result<RgbaImage> {
        self.check_inputs(images)?;
        let [w, h] = self.size;
        let g = &self.graph;
        let mut inputs = [None; 2];
        for (&slot, image) in self.slots.iter().zip(images) {
            inputs[slot as usize] = Some(image);
        }
        let image = |slot: u8| inputs[slot as usize].unwrap();
        let nodes: Vec<_> = g
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| g.live[*i])
            .collect();
        let mut out = RgbaImage::new(w, h);
        let stride = w as usize * 4;
        let threads = thread::available_parallelism()
            .map_or(1, |x| x.get())
            .min(32);
        let rows = (h as usize).div_ceil(threads).max(4);
        let scalar_output = g.output_shape().size() == 1;
        let render = |start: usize, bytes: &mut [u8]| {
            let mut values = vec![[0.; 4]; g.nodes.len()];
            let mut shade = |x: f32, y: f32| {
                for &(id, n) in &nodes {
                    let val = |id: Id| values[id][0];
                    values[id] = match n.op {
                        Op::Input(ref axis) => [if axis == "x" { x } else { y }; 4],
                        Op::Const(bits) => [f32::from_bits(bits); 4],
                        Op::Unary(op, a) if n.shape.size() == 1 => [unary(op, val(a)); 4],
                        Op::Unary(op, a) => values[a].map(|x| unary(op, x)),
                        Op::Binary(op, a, b) if n.shape.size() == 1 => {
                            [binary(op, val(a), val(b)); 4]
                        }
                        Op::Binary(op, a, b) => from_fn(|i| binary(op, values[a][i], values[b][i])),
                        Op::Where(t, a, b) => {
                            from_fn(|i| values[if values[t][i] != 0. { a } else { b }][i])
                        }
                        Op::Pixel(Pixel::Color(c)) => c.map(val),
                        Op::Pixel(Pixel::Channel(c, i)) => [values[c][i as usize]; 4],
                        Op::Pixel(Pixel::Noise(a, b)) => [noise(val(a), val(b)); 4],
                        Op::Pixel(Pixel::Sample { slot, u, v }) => {
                            sample(image(slot), val(u), val(v))
                        }
                        Op::Pixel(Pixel::Texel { slot, x, y }) => {
                            let src = image(slot);
                            if src.dimensions() == (w, h) {
                                texel(src, val(x) as i32, val(y) as i32)
                            } else {
                                sample(src, val(x) / w as f32, val(y) / h as f32)
                            }
                        }
                        _ => unreachable!("non-pixel expression"),
                    };
                }
                let mut out = values[g.output];
                if scalar_output {
                    out[3] = 1.;
                }
                out.map(|v| v.clamp(0., 1.))
            };
            let grid = self.grid;
            for (row, line) in bytes.chunks_exact_mut(stride).enumerate() {
                let y = (start + row) as f32;
                for (col, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = col as f32;
                    let out = if grid == 1 {
                        shade(x + 0.5, y + 0.5)
                    } else {
                        let mut sum = [0.; 4];
                        for j in 0..grid {
                            for i in 0..grid {
                                let offset = |n| (n as f32 + 0.5) / grid as f32;
                                let c = shade(x + offset(i), y + offset(j));
                                for k in 0..3 {
                                    sum[k] += c[k] * c[3];
                                }
                                sum[3] += c[3];
                            }
                        }
                        let a = sum[3].max(1e-8);
                        [
                            sum[0] / a,
                            sum[1] / a,
                            sum[2] / a,
                            sum[3] / (grid * grid) as f32,
                        ]
                    };
                    pixel.copy_from_slice(&out.map(|v| (v * 255.).round_ties_even() as u8));
                }
            }
        };
        thread::scope(|scope| {
            for (i, chunk) in out.as_mut().chunks_mut(stride * rows).enumerate() {
                let render = &render;
                scope.spawn(move || render(i * rows, chunk));
            }
        });
        Ok(out)
    }
}
