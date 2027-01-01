//! Typed, immutable 1–4 lane expressions shared by both shader stages and the CPU.
use anyhow::{Result, bail, ensure};
use glam::{Mat4, Vec4};
use std::collections::HashMap;

pub(super) type Id = usize;
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Attr {
    Position,
    Normal,
    Uv,
    Color,
    Eye,
    Time,
    World,
    View,
    Base,
    Alpha,
    Shaded,
    Varying,
    Depth,
}
impl Attr {
    pub fn lookup(s: &str) -> Option<(Self, usize)> {
        use Attr::*;
        Some(match s {
            "position" => (Position, 3),
            "normal" => (Normal, 3),
            "uv" => (Uv, 2),
            "color" => (Color, 4),
            "eye" => (Eye, 3),
            "time" => (Time, 1),
            "world" => (World, 3),
            "view" => (View, 3),
            "base" => (Base, 3),
            "alpha" => (Alpha, 1),
            "shaded" => (Shaded, 3),
            "varying" => (Varying, 4),
            "depth" => (Depth, 1),
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        use Attr::*;
        match self {
            Position => "position",
            Normal => "normal",
            Uv => "uv",
            Color => "color",
            Eye => "eye",
            Time => "time",
            World => "world",
            View => "view",
            Base => "base",
            Alpha => "alpha",
            Shaded => "shaded",
            Varying => "varying",
            Depth => "depth",
        }
    }
}
pub(super) const NATTR: usize = Attr::Depth as usize + 1;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Op {
    Const([u32; 4]),
    Var(Attr),
    Field(Vec<usize>),
    Call(String),
}
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Node {
    pub op: Op,
    pub args: Vec<Id>,
    pub lanes: usize,
}
#[derive(Default, Clone, Debug)]
pub(super) struct Graph {
    pub nodes: Vec<Node>,
    depths: Vec<usize>,
    intern: HashMap<Node, Id>,
    pub folded: usize,
    pub common: usize,
}
#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(super) struct Program {
    pub ops: Vec<Id>,
    pub roots: Vec<Option<Id>>,
}

fn pack(mut value: Vec4, lanes: usize) -> Vec4 {
    if lanes == 1 {
        return Vec4::splat(value.x);
    }
    for i in lanes..4 {
        value[i] = 0.;
    }
    value
}

impl Graph {
    pub fn len(&self, id: Id) -> usize {
        self.nodes[id].lanes
    }
    pub fn var(&mut self, attr: Attr, lanes: usize) -> Result<Id> {
        self.insert(Node {
            op: Op::Var(attr),
            args: vec![],
            lanes,
        })
    }
    pub fn constant(&mut self, v: Vec4, lanes: usize) -> Result<Id> {
        let value = pack(v, lanes);
        ensure!(
            value.is_finite(),
            "Constant expression is not finite. Check divisors and operand ranges"
        );
        self.insert(Node {
            op: Op::Const(value.to_array().map(f32::to_bits)),
            args: vec![],
            lanes,
        })
    }
    pub fn number(&mut self, v: f32) -> Result<Id> {
        self.constant(Vec4::splat(v), 1)
    }
    pub fn value(&self, id: Id) -> Option<Vec4> {
        if let Op::Const(bits) = self.nodes[id].op {
            Some(Vec4::from_array(bits.map(f32::from_bits)))
        } else {
            None
        }
    }
    fn insert(&mut self, node: Node) -> Result<Id> {
        if let Some(&id) = self.intern.get(&node) {
            if !matches!(node.op, Op::Const(_) | Op::Var(_)) {
                self.common += 1;
            }
            return Ok(id);
        }
        let depth = node.args.iter().map(|i| self.depths[*i]).max().unwrap_or(0) + 1;
        let id = self.nodes.len();
        ensure!(
            id < 16384 && depth <= 128,
            "Scene expression is too large or nested too deeply"
        );
        self.intern.insert(node.clone(), id);
        self.nodes.push(node);
        self.depths.push(depth);
        Ok(id)
    }
    fn fold(&mut self, n: Node) -> Result<Id> {
        if n.args.iter().all(|&i| self.value(i).is_some())
            && !matches!(&n.op,Op::Call(s) if s=="sample" || s=="project")
        {
            let v = compute(self, &n, |i| self.value(i).unwrap());
            self.folded += 1;
            self.constant(v, n.lanes)
        } else {
            self.insert(n)
        }
    }
    pub fn field(&mut self, id: Id, name: &str) -> Result<Id> {
        ensure!(
            !name.is_empty() && name.len() <= 4,
            "A swizzle must contain 1 to 4 letters"
        );
        let mut indices = Vec::new();
        for ch in name.chars() {
            let Some(i) = "xyzw".find(ch).or_else(|| "rgba".find(ch)) else {
                bail!("Unknown swizzle .{name}")
            };
            ensure!(
                i < self.len(id),
                "A value with {} components does not have a .{ch} component",
                self.len(id)
            );
            indices.push(i);
        }
        self.fold(Node {
            lanes: indices.len(),
            op: Op::Field(indices),
            args: vec![id],
        })
    }
    pub fn call(&mut self, name: &str, mut args: Vec<Id>) -> Result<Id> {
        let dims: Vec<_> = args.iter().map(|&i| self.len(i)).collect();
        let widest = dims.iter().copied().max().unwrap_or(1);
        let broadcast = || -> Result<usize> {
            ensure!(
                dims.iter().all(|&n| n == 1 || n == widest),
                "`{name}` cannot combine dimensions {dims:?}"
            );
            Ok(widest)
        };
        let op = match name {
            "rgb" | "rgb8" => "vec3",
            "rgba" | "rgba8" => "vec4",
            _ => name,
        };
        let lanes = match (op, dims.as_slice()) {
            ("vec2" | "vec3" | "vec4", fields) => {
                let n = (op.as_bytes()[3] - b'0') as usize;
                ensure!(
                    fields == [1] || fields.iter().sum::<usize>() == n,
                    "{name} requires {n} components"
                );
                n
            }
            (
                "neg" | "sin" | "cos" | "abs" | "sqrt" | "exp" | "log" | "floor" | "ceil" | "fract"
                | "saturate" | "tan" | "sign",
                &[n],
            ) => n,
            (
                "+" | "-" | "*" | "/" | "<" | "<=" | ">" | ">=" | "==" | "!=" | "min" | "max"
                | "pow" | "step",
                [_, _],
            ) => broadcast()?,
            ("clamp" | "smoothstep" | "mix" | "where", [_, _, _]) => broadcast()?,
            ("dot" | "distance", &[a, b]) if a == b && a > 1 => 1,
            ("length", &[n]) if n > 1 => 1,
            ("normalize", &[n]) if n > 1 => n,
            ("cross", [3, 3]) => 3,
            ("reflect", &[a, b]) if a == b && a > 1 => a,
            ("project", [3]) => 4,
            ("sample", [2]) => 4,
            ("sample", [1, 1]) => {
                let uv = self.call("vec2", args)?;
                args = vec![uv];
                4
            }
            _ => bail!("Unknown function or incompatible argument dimensions for {name}{dims:?}"),
        };
        if op == "/"
            && let Some(divisor) = self.value(args[1])
        {
            ensure!((0..lanes).all(|k| divisor[k] != 0.), "Division by zero");
        }
        let id = self.fold(Node {
            op: Op::Call(op.into()),
            args,
            lanes,
        })?;
        if matches!(name, "rgb8" | "rgba8") {
            let scale = self.number(255.)?;
            self.call("/", vec![id, scale])
        } else {
            Ok(id)
        }
    }

    pub fn program(&self, roots: Vec<Option<Id>>, vertex: bool) -> Result<Program> {
        let mut live = vec![false; self.nodes.len()];
        for &id in roots.iter().flatten() {
            live[id] = true;
        }
        let mut ops = vec![];
        for (i, n) in self.nodes.iter().enumerate().rev() {
            if !live[i] {
                continue;
            }
            if vertex {
                if let Op::Var(v) = n.op {
                    ensure!(
                        (v as usize) < Attr::World as usize,
                        "The vertex stage cannot read the fragment variable `{}`",
                        v.name()
                    );
                }
                ensure!(
                    !matches!(&n.op,Op::Call(s) if s=="sample"),
                    "sample is only available in the fragment stage"
                );
            } else {
                ensure!(
                    !matches!(&n.op,Op::Call(s) if s=="project"),
                    "project is only available in the vertex stage"
                );
            }
            ops.push(i);
            for &a in &n.args {
                live[a] = true;
            }
        }
        ops.reverse();
        Ok(Program { ops, roots })
    }
    pub fn finish(&mut self) {
        self.intern = HashMap::new();
        self.depths = vec![];
    }
}

fn compute(g: &Graph, node: &Node, get: impl Fn(Id) -> Vec4) -> Vec4 {
    let ids = &node.args;
    if let Op::Field(indices) = &node.op {
        let mut v = Vec4::ZERO;
        let source = get(ids[0]);
        for (i, &j) in indices.iter().enumerate() {
            v[i] = source[j];
        }
        return pack(v, node.lanes);
    }
    let Op::Call(op) = &node.op else {
        unreachable!()
    };
    let a = get(ids[0]);
    if op.starts_with("vec") {
        if ids.len() == 1 {
            return pack(a, node.lanes);
        }
        let mut out = Vec4::ZERO;
        let mut k = 0;
        for &id in ids {
            let v = get(id);
            for j in 0..g.len(id) {
                out[k] = v[j];
                k += 1;
            }
        }
        return pack(out, node.lanes);
    }
    let b = ids.get(1).map_or(Vec4::ZERO, |&i| get(i));
    let c = ids.get(2).map_or(Vec4::ZERO, |&i| get(i));
    let per = |f: fn(f32, f32, f32) -> f32| {
        Vec4::from_array(std::array::from_fn(|i| f(a[i], b[i], c[i])))
    };
    let v = match op.as_str() {
        "neg" => -a,
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" => a / b,
        "sin" => a.map(f32::sin),
        "cos" => a.map(f32::cos),
        "tan" => a.map(f32::tan),
        "abs" => a.abs(),
        "sqrt" => a.map(f32::sqrt),
        "exp" => a.map(f32::exp),
        "log" => a.map(f32::ln),
        "floor" => a.floor(),
        "ceil" => a.ceil(),
        "fract" => a - a.floor(),
        "sign" => a.map(|v| if v == 0. { 0. } else { v.signum() }),
        "min" => a.min(b),
        "max" => a.max(b),
        "saturate" => a.clamp(Vec4::ZERO, Vec4::ONE),
        "clamp" => a.max(b).min(c),
        "pow" => per(|a, b, _| a.powf(b)),
        "mix" => a + (b - a) * c,
        "smoothstep" => per(|a, b, x| {
            let t = ((x - a) / (b - a)).clamp(0., 1.);
            t * t * (3. - 2. * t)
        }),
        "step" => per(|edge, x, _| f32::from(x >= edge)),
        "where" => per(|a, b, c| if a != 0. { b } else { c }),
        "<" => per(|a, b, _| f32::from(a < b)),
        "<=" => per(|a, b, _| f32::from(a <= b)),
        ">" => per(|a, b, _| f32::from(a > b)),
        ">=" => per(|a, b, _| f32::from(a >= b)),
        "==" => per(|a, b, _| f32::from(a == b)),
        "!=" => per(|a, b, _| f32::from(a != b)),
        "dot" => Vec4::splat(a.dot(b)),
        "length" => Vec4::splat(a.length()),
        "distance" => Vec4::splat(a.distance(b)),
        "normalize" => a / a.length_squared().max(1e-16).sqrt(),
        "cross" => a.truncate().cross(b.truncate()).extend(0.),
        "reflect" => a - 2. * a.dot(b) * b,
        _ => unreachable!(),
    };
    pack(v, node.lanes)
}

impl Program {
    pub fn uses(&self, g: &Graph, attr: Attr) -> bool {
        self.ops
            .iter()
            .any(|&i| matches!(g.nodes[i].op, Op::Var(v) if v==attr))
    }
    pub fn samples(&self, g: &Graph) -> bool {
        self.ops
            .iter()
            .any(|&i| matches!(&g.nodes[i].op,Op::Call(s) if s=="sample"))
    }
    pub fn eval(
        &self,
        g: &Graph,
        vars: &[Vec4; NATTR],
        mvp: &Mat4,
        sample: impl Fn(Vec4) -> Vec4,
        out: &mut [Vec4],
    ) {
        for &id in &self.ops {
            let n = &g.nodes[id];
            out[id] = match &n.op {
                Op::Const(bits) => Vec4::from_array(bits.map(f32::from_bits)),
                Op::Var(attr) => pack(vars[*attr as usize], n.lanes),
                Op::Call(s) if s == "project" => *mvp * out[n.args[0]].truncate().extend(1.),
                Op::Call(s) if s == "sample" => sample(out[n.args[0]]),
                _ => compute(g, n, |i| out[i]),
            };
        }
    }
}
