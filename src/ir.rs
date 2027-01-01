//! Shape-checked, immutable tensor graph. IDs are in topological order.
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

pub type Id = usize;
pub type Shapes = BTreeMap<String, Shape>;
pub type Data = BTreeMap<String, Vec<f32>>;
pub const MAX_ELEMENTS: u32 = 1 << 25; // WebGPU's portable 128 MiB storage buffer
pub const MAX_RANK: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Shape(Vec<u32>);

impl Shape {
    pub fn new(dims: impl Into<Vec<u32>>) -> Result<Self> {
        let dims = dims.into();
        ensure!(
            dims.len() <= MAX_RANK,
            "At most {MAX_RANK} dimensions are supported"
        );
        let mut n = 1;
        for &d in &dims {
            ensure!(d > 0, "Dimensions must be positive integers");
            ensure!(
                d <= MAX_ELEMENTS / n,
                "A tensor cannot exceed {MAX_ELEMENTS} f32 elements"
            );
            n *= d;
        }
        Ok(Self(dims))
    }
    pub fn dims(&self) -> &[u32] {
        &self.0
    }
    pub fn size(&self) -> u32 {
        self.0.iter().product()
    }
    pub fn last(&self) -> u32 {
        self.0.last().copied().unwrap_or(1)
    }
    pub fn bytes(&self) -> u64 {
        u64::from(self.size()) * 4
    }
    pub(crate) fn matrix(&self) -> Result<(u32, u32)> {
        match self.dims() {
            &[m, n] => Ok((m, n)),
            dims => bail!("Expected a 2D matrix, got shape {dims:?}"),
        }
    }

    pub(crate) fn broadcast(&self, rhs: &Self) -> Result<Self> {
        let mut out = vec![1; self.0.len().max(rhs.0.len())];
        for shape in [self, rhs] {
            for (d, &e) in out.iter_mut().rev().zip(shape.0.iter().rev()) {
                ensure!(
                    *d == e || *d == 1 || e == 1,
                    "Cannot broadcast {:?} and {:?}. Corresponding dimensions, starting on the right, must match or be 1",
                    self.0,
                    rhs.0
                );
                *d = (*d).max(e);
            }
        }
        Self::new(out)
    }

    // For each non-broadcast axis, (input stride, output stride, extent).
    pub(crate) fn strides_from(&self, out: &Shape) -> Vec<(u32, u32, u32)> {
        let mut s = Vec::new();
        let (mut a, mut b) = (1, 1);
        for (&x, &y) in self.0.iter().rev().zip(out.0.iter().rev()) {
            if x != 1 {
                s.push((a, b, x));
            }
            a *= x;
            b *= y;
        }
        s
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Unary {
    Neg,
    Relu,
    Abs,
    Sqrt,
    Exp,
    Log,
    Tanh,
    Sigmoid,
    Sin,
    Cos,
    Floor,
    Ceil,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Max,
    Min,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Reduction {
    Sum,
    Max,
}

/// Render-only nodes. A color occupies four f32 lanes in straight RGBA order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pixel {
    Color([Id; 4]),
    Channel(Id, u8),
    Texel { slot: u8, x: Id, y: Id },
    Sample { slot: u8, u: Id, v: Id },
    Noise(Id, Id),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Op {
    Input(String),
    Pixel(Pixel),
    Literal(Vec<u32>),
    Const(u32),
    Arange,
    Unary(Unary, Id),
    Binary(Binary, Id, Id),
    Where(Id, Id, Id),
    Shift(Id, i32, i32),
    Reshape(Id),
    Transpose(Id),
    Matmul(Id, Id),
    // Reduce consecutive rows of 'width' elements. Only the last row may be short.
    Reduce { x: Id, kind: Reduction, width: u32 },
    Softmax(Id),
}

impl Op {
    pub fn children(&self) -> impl Iterator<Item = Id> {
        use Pixel::*;
        let ids = match *self {
            Self::Unary(_, x)
            | Self::Shift(x, _, _)
            | Self::Reshape(x)
            | Self::Transpose(x)
            | Self::Softmax(x)
            | Self::Pixel(Channel(x, _))
            | Self::Reduce { x, .. } => [Some(x), None, None, None],
            Self::Binary(_, a, b)
            | Self::Matmul(a, b)
            | Self::Pixel(Noise(a, b) | Sample { u: a, v: b, .. } | Texel { x: a, y: b, .. }) => {
                [Some(a), Some(b), None, None]
            }
            Self::Where(a, b, c) => [Some(a), Some(b), Some(c), None],
            Self::Pixel(Color(channels)) => channels.map(Some),
            _ => [None; 4],
        };
        ids.into_iter().flatten()
    }
    pub fn is_input(&self) -> bool {
        matches!(self, Self::Input(_) | Self::Literal(_))
    }
    pub fn is_core(&self) -> bool {
        matches!(
            self,
            Self::Matmul(..) | Self::Reduce { .. } | Self::Softmax(_)
        )
    }
    pub fn is_map(&self) -> bool {
        matches!(self, Self::Unary(..) | Self::Binary(..) | Self::Where(..))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub op: Op,
    pub shape: Shape,
    depth: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Optimizations {
    pub folded: usize,
    pub common: usize,
    pub dead: usize,
    pub split_reductions: usize,
}

#[derive(Debug)]
pub struct Graph {
    pub(crate) nodes: Vec<Node>,
    pub(crate) output: Id,
    pub(crate) live: Vec<bool>,
    pub(crate) stats: Optimizations,
}

impl Graph {
    pub fn output_shape(&self) -> &Shape {
        self.shape(self.output)
    }
    pub fn inputs(&self) -> Shapes {
        self.nodes
            .iter()
            .zip(&self.live)
            .filter_map(|(node, &live)| match &node.op {
                Op::Input(name) if live => Some((name.clone(), node.shape.clone())),
                _ => None,
            })
            .collect()
    }
    pub fn optimizations(&self) -> &Optimizations {
        &self.stats
    }
    pub(crate) fn op(&self, id: Id) -> &Op {
        &self.nodes[id].op
    }
    pub(crate) fn shape(&self, id: Id) -> &Shape {
        &self.nodes[id].shape
    }
    pub(crate) fn size(&self, id: Id) -> u32 {
        self.shape(id).size()
    }
    pub fn validate_data(&self, data: &Data) -> Result<()> {
        for (name, shape) in self.inputs() {
            let x = data.get(&name).ok_or_else(|| {
                anyhow::anyhow!("Missing input {name} of shape {:?}", shape.dims())
            })?;
            ensure!(
                x.len() == shape.size() as usize,
                "Input {name} requires {} values, got {}",
                shape.size(),
                x.len()
            );
            ensure!(
                x.iter().all(|v| v.is_finite()),
                "Input {name} must contain finite numbers"
            );
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Builder {
    nodes: Vec<Node>,
    intern: HashMap<(Op, Shape), Id>,
    stats: Optimizations,
}

impl Builder {
    pub fn add(&mut self, op: Op, shape: Shape) -> Result<Id> {
        let key = (op, shape);
        if let Some(&id) = self.intern.get(&key) {
            if !matches!(key.0, Op::Const(_)) {
                self.stats.common += 1;
            }
            return Ok(id);
        }
        let id = self.nodes.len();
        let depth = key
            .0
            .children()
            .map(|x| self.nodes[x].depth)
            .max()
            .unwrap_or(0)
            + 1;
        ensure!(
            depth <= 128 && id < 8192,
            "Expression graph is too large. Split the program"
        );
        self.nodes.push(Node {
            op: key.0.clone(),
            shape: key.1.clone(),
            depth,
        });
        self.intern.insert(key, id);
        Ok(id)
    }
    pub fn shape(&self, x: Id) -> &Shape {
        &self.nodes[x].shape
    }
    pub fn number(&mut self, v: f32) -> Result<Id> {
        ensure!(v.is_finite(), "Number is outside the finite f32 range");
        self.add(Op::Const(v.to_bits()), Shape(Vec::new()))
    }
    pub(crate) fn op(&self, id: Id) -> &Op {
        &self.nodes[id].op
    }
    pub(crate) fn value(&self, id: Id) -> Option<f32> {
        match self.nodes[id].op {
            Op::Const(v) => Some(f32::from_bits(v)),
            _ => None,
        }
    }
    pub fn unary(&mut self, op: Unary, x: Id) -> Result<Id> {
        if let (Unary::Neg, Some(v)) = (op, self.value(x)) {
            self.stats.folded += 1;
            return self.number(-v);
        }
        if let (Unary::Relu, Op::Unary(Unary::Relu, _)) = (op, &self.nodes[x].op) {
            self.stats.folded += 1;
            return Ok(x);
        }
        self.add(Op::Unary(op, x), self.shape(x).clone())
    }
    pub fn binary(&mut self, op: Binary, a: Id, b: Id) -> Result<Id> {
        use Binary::*;
        let (x, y) = (self.value(a), self.value(b));
        if let (Some(x), Some(y)) = (x, y) {
            let v = match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div => x / y,
                Max => x.max(y),
                Min => x.min(y),
                Lt => f32::from(x < y),
                Le => f32::from(x <= y),
                Gt => f32::from(x > y),
                Ge => f32::from(x >= y),
                Eq => f32::from(x == y),
                Ne => f32::from(x != y),
            };
            ensure!(
                v.is_finite(),
                "Constant expression is not finite. Check divisors and operand ranges"
            );
            self.stats.folded += 1;
            return self.number(v);
        }
        if (matches!(op, Mul | Div) && y == Some(1.0)) || (op == Mul && x == Some(1.0)) {
            self.stats.folded += 1;
            return Ok(if y == Some(1.0) { a } else { b });
        }
        let shape = self.shape(a).broadcast(self.shape(b))?;
        self.add(Op::Binary(op, a, b), shape)
    }
    pub fn matmul(&mut self, a: Id, b: Id) -> Result<Id> {
        let (m, k) = self.shape(a).matrix()?;
        let (k2, n) = self.shape(b).matrix()?;
        ensure!(
            k == k2,
            "Matrix inner dimensions do not match. Left matrix has {k} columns, right matrix has {k2} rows"
        );
        self.add(Op::Matmul(a, b), Shape::new([m, n])?)
    }
    pub fn reduce(&mut self, x: Id, kind: Reduction, rows: bool, mean: bool) -> Result<Id> {
        let mut dims = self.shape(x).0.clone();
        let width = if rows {
            let d = dims.last_mut().ok_or_else(|| {
                anyhow::anyhow!("A row reduction requires at least one dimension")
            })?;
            std::mem::replace(d, 1)
        } else {
            self.shape(x).size()
        };
        let shape = if rows { Shape(dims) } else { Shape(vec![]) };
        let (mut arg, mut len) = (x, width);
        // A lone workgroup cannot saturate a device for large global reductions.
        while !rows && len > 4096 {
            len = len.div_ceil(1024);
            arg = self.add(
                Op::Reduce {
                    x: arg,
                    kind,
                    width: 1024,
                },
                Shape::new([len])?,
            )?;
            self.stats.split_reductions += 1;
        }
        let result = self.add(
            Op::Reduce {
                x: arg,
                kind,
                width: len,
            },
            shape,
        )?;
        if mean {
            let d = self.number(width as f32)?;
            self.binary(Binary::Div, result, d)
        } else {
            Ok(result)
        }
    }
    pub fn finish(mut self, output: Id) -> Graph {
        let mut live = vec![false; self.nodes.len()];
        live[output] = true;
        for i in (0..self.nodes.len()).rev() {
            if live[i] {
                for x in self.nodes[i].op.children() {
                    live[x] = true;
                }
            }
        }
        self.stats.dead = live.iter().filter(|&&v| !v).count();
        Graph {
            nodes: self.nodes,
            output,
            live,
            stats: self.stats,
        }
    }
}
