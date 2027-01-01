//! Lower drawing and filter functions to a small set of typed pixel primitives.
//! These expansions go through the same interner as user expressions.
use crate::ir::{Binary::*, *};
use anyhow::{Result, bail, ensure};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(crate) struct PixelEnv {
    x: Id,
    y: Id,
    u: Id,
    v: Id,
    width: Id,
    height: Id,
}

impl PixelEnv {
    pub fn new(g: &mut Builder, vars: &mut HashMap<&str, Id>, [w, h]: [u32; 2]) -> Result<Self> {
        let x = g.add(Op::Input("x".into()), Shape::new([])?)?;
        let y = g.add(Op::Input("y".into()), Shape::new([])?)?;
        let width = g.number(w as f32)?;
        let height = g.number(h as f32)?;
        let u = g.binary(Div, x, width)?;
        let v = g.binary(Div, y, height)?;
        vars.extend([
            ("x", x),
            ("y", y),
            ("width", width),
            ("height", height),
            ("u", u),
            ("v", v),
            ("image", g.texel(0, x, y)?),
            ("image2", g.texel(1, x, y)?),
        ]);
        Ok(Self {
            x,
            y,
            u,
            v,
            width,
            height,
        })
    }

    pub fn call(&self, g: &mut Builder, name: &str, args: &[Id]) -> Result<Id> {
        let Self {
            u,
            v,
            width,
            height,
            ..
        } = *self;
        match (name, args) {
            ("rgb" | "rgb8", &[r, gc, b]) => {
                let a = g.number(if name == "rgb" { 1. } else { 255. })?;
                g.pack([r, gc, b, a], name == "rgb8")
            }
            ("rgba" | "rgba8", &[r, gc, b, a]) => g.pack([r, gc, b, a], name == "rgba8"),
            ("red", &[c]) => g.channel(c, 0),
            ("green", &[c]) => g.channel(c, 1),
            ("blue", &[c]) => g.channel(c, 2),
            ("alpha", &[c]) => g.channel(c, 3),
            ("luma", &[c]) => g.luma(c),
            ("gray", &[c]) => {
                let l = g.luma(c)?;
                let a = g.channel(c, 3)?;
                g.pack([l, l, l, a], false)
            }
            ("invert", &[c]) => {
                let one = g.number(1.)?;
                let inv = g.binary(Sub, one, c)?;
                let a = g.channel(c, 3)?;
                g.with_alpha(inv, a)
            }
            ("opacity", &[c, amount]) => {
                let a = g.channel(c, 3)?;
                let a = g.binary(Mul, a, amount)?;
                g.with_alpha(c, a)
            }
            ("over", &[fg, bg]) => {
                // Source-over in straight alpha. Weight the two colors exactly once.
                let a = g.channel(fg, 3)?;
                let b = g.channel(bg, 3)?;
                let one = g.number(1.)?;
                let inv = g.binary(Sub, one, a)?;
                let wb = g.binary(Mul, b, inv)?;
                let out_a = g.binary(Add, a, wb)?;
                let f = g.binary(Mul, fg, a)?;
                let back = g.binary(Mul, bg, wb)?;
                let rgb = g.binary(Add, f, back)?;
                g.unpremultiply(rgb, out_a)
            }
            ("mix", &[a, b, t]) => {
                let diff = g.binary(Sub, b, a)?;
                let part = g.binary(Mul, diff, t)?;
                g.binary(Add, a, part)
            }
            ("smoothstep", &[lo, hi, x]) => {
                let n = g.binary(Sub, x, lo)?;
                let d = g.binary(Sub, hi, lo)?;
                ensure!(g.value(d) != Some(0.), "smoothstep edges must differ");
                let q = g.binary(Div, n, d)?;
                let t = g.saturate(q)?;
                let square = g.binary(Mul, t, t)?;
                let twice = g.binary(Add, t, t)?;
                let three = g.number(3.)?;
                let blend = g.binary(Sub, three, twice)?;
                g.binary(Mul, square, blend)
            }
            ("fract", &[x]) => {
                let n = g.unary(Unary::Floor, x)?;
                g.binary(Sub, x, n)
            }
            ("noise", &[x, y]) => {
                g.scalars(&[x, y])?;
                g.add(Op::Pixel(Pixel::Noise(x, y)), Shape::new([])?)
            }
            ("length", &[x, y]) => {
                g.scalars(&[x, y])?;
                g.length(x, y)
            }
            ("circle", &[cx, cy, r]) => {
                g.scalars(args)?;
                let x = g.binary(Sub, u, cx)?;
                let y = g.binary(Sub, v, cy)?;
                let x = g.binary(Mul, x, width)?;
                let y = g.binary(Mul, y, height)?;
                let d = g.length(x, y)?;
                let radius = g.binary(Mul, r, height)?;
                let inside = g.binary(Sub, radius, d)?;
                g.coverage(inside)
            }
            ("rect", &[left, top, right, bottom]) => {
                g.scalars(args)?;
                let l = g.binary(Sub, u, left)?;
                let r = g.binary(Sub, right, u)?;
                let t = g.binary(Sub, v, top)?;
                let b = g.binary(Sub, bottom, v)?;
                let dx = g.binary(Min, l, r)?;
                let dy = g.binary(Min, t, b)?;
                let dx = g.binary(Mul, dx, width)?;
                let dy = g.binary(Mul, dy, height)?;
                let inside = g.binary(Min, dx, dy)?;
                g.coverage(inside)
            }
            ("sample", &[input, s, t]) => {
                g.scalars(&[s, t])?;
                let slot = match *g.op(input) {
                    Op::Pixel(Pixel::Texel { slot, x, y }) if (x, y) == (self.x, self.y) => slot,
                    _ => bail!("The first argument to sample must be the original image or image2"),
                };
                if (s, t) == (u, v) {
                    return Ok(input);
                }
                g.add(
                    Op::Pixel(Pixel::Sample { slot, u: s, v: t }),
                    Shape::new([4])?,
                )
            }
            ("shift", &[input, dy, dx]) => {
                let offset = |id| match g.value(id) {
                    Some(n) if n.fract() == 0. && n.abs() <= super::MAX_DIMENSION as f32 => {
                        Ok(n as i32)
                    }
                    _ => bail!(
                        "shift requires constant integer offsets within ±{}",
                        super::MAX_DIMENSION
                    ),
                };
                self.shift(g, input, offset(dx)?, offset(dy)?)
            }
            ("blur" | "sharpen", &[input]) => {
                let blur = g.blur(self, input)?;
                if name == "blur" {
                    return Ok(blur);
                }
                let diff = g.binary(Sub, input, blur)?;
                let sharp = g.binary(Add, input, diff)?;
                if g.shape(input).size() == 1 {
                    return Ok(sharp);
                }
                let a = g.channel(input, 3)?;
                g.with_alpha(sharp, a)
            }
            ("edges", &[input]) => g.edges(self, input),
            _ => bail!(
                "Unknown picture function `{name}` or wrong argument count (got {})",
                args.len()
            ),
        }
    }
    // Re-evaluate the input expression at a neighboring center. Substitution
    // operates on the DAG, so shared subexpressions stay shared. Clamping at
    // each shift preserves borders even for nested shifts in opposite directions.
    fn shift(&self, g: &mut Builder, input: Id, dx: i32, dy: i32) -> Result<Id> {
        if (dx, dy) == (0, 0) {
            return Ok(input);
        }
        let mut axis = |coordinate, dim, offset| -> Result<Id> {
            if offset == 0 {
                return Ok(coordinate);
            }
            let half = g.number(0.5)?;
            let delta = g.number(offset as f32)?;
            let p = g.binary(Add, coordinate, delta)?;
            let last = g.binary(Sub, dim, half)?;
            let lo = g.binary(Max, p, half)?;
            g.binary(Min, lo, last)
        };
        let x = axis(self.x, self.width, dx)?;
        let y = axis(self.y, self.height, dy)?;
        let mut memo = HashMap::from([(self.x, x), (self.y, y)]);
        g.substitute_pixel(input, &mut memo)
    }
}

impl Builder {
    fn scalars(&self, ids: &[Id]) -> Result<()> {
        ensure!(
            ids.iter().all(|&id| self.shape(id).size() == 1),
            "Expected a scalar. Extract a value with red, green, blue, alpha or luma"
        );
        Ok(())
    }
    fn pack(&mut self, mut rgba: [Id; 4], bytes: bool) -> Result<Id> {
        self.scalars(&rgba)?;
        if bytes {
            let scale = self.number(255.)?;
            for id in &mut rgba {
                *id = self.binary(Div, *id, scale)?;
            }
        }
        self.add(Op::Pixel(Pixel::Color(rgba)), Shape::new([4])?)
    }
    fn channel(&mut self, id: Id, index: u8) -> Result<Id> {
        ensure!(
            self.shape(id).size() == 4,
            "Expected a color. Use rgb, rgba or image"
        );
        if let Op::Pixel(Pixel::Color(ids)) = self.op(id) {
            return Ok(ids[index as usize]);
        }
        self.add(Op::Pixel(Pixel::Channel(id, index)), Shape::new([])?)
    }
    fn with_alpha(&mut self, color: Id, a: Id) -> Result<Id> {
        let r = self.channel(color, 0)?;
        let g = self.channel(color, 1)?;
        let b = self.channel(color, 2)?;
        self.pack([r, g, b, a], false)
    }
    fn unpremultiply(&mut self, color: Id, a: Id) -> Result<Id> {
        let epsilon = self.number(1e-8)?;
        let denom = self.binary(Max, a, epsilon)?;
        let rgb = self.binary(Div, color, denom)?;
        self.with_alpha(rgb, a)
    }
    fn luma(&mut self, c: Id) -> Result<Id> {
        let mut channel = |i, w| -> Result<Id> {
            let x = self.channel(c, i)?;
            let k = self.number(w)?;
            self.binary(Mul, x, k)
        };
        let r = channel(0, 0.2126)?;
        let g = channel(1, 0.7152)?;
        let b = channel(2, 0.0722)?;
        let rg = self.binary(Add, r, g)?;
        self.binary(Add, rg, b)
    }
    fn length(&mut self, x: Id, y: Id) -> Result<Id> {
        let xx = self.binary(Mul, x, x)?;
        let yy = self.binary(Mul, y, y)?;
        let d = self.binary(Add, xx, yy)?;
        self.unary(Unary::Sqrt, d)
    }
    fn saturate(&mut self, x: Id) -> Result<Id> {
        let zero = self.number(0.)?;
        let one = self.number(1.)?;
        let clamped = self.binary(Max, x, zero)?;
        self.binary(Min, clamped, one)
    }
    fn coverage(&mut self, d: Id) -> Result<Id> {
        let half = self.number(0.5)?;
        let t = self.binary(Add, d, half)?;
        self.saturate(t)
    }
    fn substitute_pixel(&mut self, id: Id, memo: &mut HashMap<Id, Id>) -> Result<Id> {
        if let Some(&new) = memo.get(&id) {
            return Ok(new);
        }
        let op = self.op(id).clone();
        let shape = self.shape(id).clone();
        let mut visit = |child| self.substitute_pixel(child, memo);
        use Pixel::*;
        let op = match op {
            Op::Const(_) => return Ok(id),
            Op::Unary(op, x) => Op::Unary(op, visit(x)?),
            Op::Binary(op, a, b) => Op::Binary(op, visit(a)?, visit(b)?),
            Op::Where(c, a, b) => Op::Where(visit(c)?, visit(a)?, visit(b)?),
            Op::Pixel(Color([r, g, b, a])) => {
                Op::Pixel(Color([visit(r)?, visit(g)?, visit(b)?, visit(a)?]))
            }
            Op::Pixel(Channel(c, i)) => Op::Pixel(Channel(visit(c)?, i)),
            Op::Pixel(Texel { slot, x, y }) => Op::Pixel(Texel {
                slot,
                x: visit(x)?,
                y: visit(y)?,
            }),
            Op::Pixel(Sample { slot, u, v }) => Op::Pixel(Sample {
                slot,
                u: visit(u)?,
                v: visit(v)?,
            }),
            Op::Pixel(Noise(x, y)) => Op::Pixel(Noise(visit(x)?, visit(y)?)),
            _ => unreachable!("non-pixel operation"),
        };
        let result = self.add(op, shape)?;
        memo.insert(id, result);
        Ok(result)
    }
    fn texel(&mut self, slot: u8, x: Id, y: Id) -> Result<Id> {
        self.add(Op::Pixel(Pixel::Texel { slot, x, y }), Shape::new([4])?)
    }
    // Binomial blur in premultiplied alpha, so invisible RGB cannot bleed.
    fn blur(&mut self, env: &PixelEnv, input: Id) -> Result<Id> {
        let scalar = self.shape(input).size() == 1;
        let mut color = self.number(0.)?;
        let mut a = color;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let c = env.shift(self, input, dx, dy)?;
                let alpha = if scalar {
                    self.number(1.)?
                } else {
                    self.channel(c, 3)?
                };
                let k = self.number(
                    (if dx == 0 { 0.5 } else { 0.25 }) * (if dy == 0 { 0.5 } else { 0.25 }),
                )?;
                let weight = self.binary(Mul, alpha, k)?;
                let part = self.binary(Mul, c, weight)?;
                color = self.binary(Add, color, part)?;
                a = self.binary(Add, a, weight)?;
            }
        }
        if scalar {
            Ok(color)
        } else {
            self.unpremultiply(color, a)
        }
    }
    fn edges(&mut self, env: &PixelEnv, input: Id) -> Result<Id> {
        let scalar = self.shape(input).size() == 1;
        let mut gx = self.number(0.)?;
        let mut gy = gx;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if (dx, dy) == (0, 0) {
                    continue;
                }
                let c = env.shift(self, input, dx, dy)?;
                let value = if scalar {
                    c
                } else {
                    let l = self.luma(c)?;
                    let a = self.channel(c, 3)?;
                    self.binary(Mul, l, a)?
                };
                let mut accumulate = |sum, dir, ortho| -> Result<Id> {
                    if dir == 0 {
                        return Ok(sum);
                    }
                    let weight = self.number(dir as f32 * if ortho == 0 { 0.5 } else { 0.25 })?;
                    let part = self.binary(Mul, value, weight)?;
                    self.binary(Add, sum, part)
                };
                gx = accumulate(gx, dx, dy)?;
                gy = accumulate(gy, dy, dx)?;
            }
        }
        self.length(gx, gy)
    }
}
