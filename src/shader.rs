//! Lower one fusion group to portable WGSL. All shapes and tile sizes are static.
use crate::{ir::*, plan::*};
use anyhow::{Result, ensure};
use std::{collections::HashMap, fmt::Write};

#[derive(Debug, Clone)]
pub struct Kernel {
    pub schedule: Schedule,
    pub workgroup: [u32; 3],
    pub dispatch: [u32; 3],
    pub wgsl: String,
}

// Linearizing group IDs keeps even large tensors within the portable 65535 grid limits.
fn grid(groups: u32) -> [u32; 3] {
    let y = groups.div_ceil(65535);
    [groups.div_ceil(y), y, 1]
}

fn index(from: &Shape, to: &Shape, i: &str) -> String {
    if from.size() == to.size() {
        return i.into();
    }
    if from.size() == 1 {
        return "0u".into();
    }
    if to.dims().ends_with(from.dims()) {
        return format!("({i} % {}u)", from.size());
    }
    let terms: Vec<_> = from
        .strides_from(to)
        .into_iter()
        .map(|(a, b, d)| format!("(({i} / {b}u) % {d}u) * {a}u"))
        .collect();
    format!("({})", terms.join(" + "))
}

pub(crate) fn wgsl_unary(op: Unary, a: &str, ty: &str) -> String {
    use Unary::*;
    match op {
        Neg => format!("-{a}"),
        Relu => format!("max({a}, {ty}(0.0))"),
        Abs => format!("abs({a})"),
        Sqrt => format!("sqrt({a})"),
        Exp => format!("exp({a})"),
        Log => format!("log({a})"),
        Tanh => format!("tanh({a})"),
        Sin => format!("sin({a})"),
        Cos => format!("cos({a})"),
        Floor => format!("floor({a})"),
        Ceil => format!("ceil({a})"),
        Sigmoid => format!("{ty}(1.0) / ({ty}(1.0) + exp(-{a}))"),
    }
}

pub(crate) fn wgsl_binary(op: Binary, a: &str, b: &str, ty: &str) -> String {
    use Binary::*;
    match op {
        Add => format!("{a} + {b}"),
        Sub => format!("{a} - {b}"),
        Mul => format!("{a} * {b}"),
        Div => format!("{a} / {b}"),
        Max => format!("max({a}, {b})"),
        Min => format!("min({a}, {b})"),
        _ => {
            let cmp = match op {
                Lt => "<",
                Le => "<=",
                Gt => ">",
                Ge => ">=",
                Eq => "==",
                Ne => "!=",
                _ => unreachable!(),
            };
            format!("select({ty}(0.0), {ty}(1.0), {a} {cmp} {b})")
        }
    }
}

struct Code<'a> {
    g: &'a Graph,
    s: &'a Stage,
    vectors: Vec<Id>,
    vector_map: bool,
    out: String,
    wg: [u32; 3],
    dispatch: [u32; 3],
    next_index: usize,
}

impl Code<'_> {
    fn expr(&mut self, x: Id, i: &str, memo: &mut HashMap<(Id, String), String>) -> String {
        if self.s.core == Some(x) {
            return "acc".into();
        }
        let key = (x, i.to_owned());
        if let Some(v) = memo.get(&key) {
            return v.clone();
        }
        // Materialize a derived index once instead of duplicating it through nested views.
        let local;
        let i = if i.len() > 12 {
            local = format!("j{}", self.next_index);
            self.next_index += 1;
            writeln!(self.out, "  let {local} = {i};").unwrap();
            &local as &str
        } else {
            i
        };
        let ty = if self.vector_map { "vec4<f32>" } else { "f32" };
        let shape = self.g.shape(x);
        let v = if self.s.inputs.contains(&x) {
            if self.vectors.contains(&x) && !self.vector_map {
                format!("arg{x}[{i} / 4u][{i} % 4u]")
            } else if self.vector_map && shape.size() == 1 {
                format!("vec4<f32>(arg{x}[0u])")
            } else {
                format!("arg{x}[{i}]")
            }
        } else {
            match *self.g.op(x) {
                Op::Arange => format!("f32({i})"),
                Op::Const(v) => format!("{ty}({:?})", f32::from_bits(v)),
                Op::Unary(op, a) => {
                    let a = self.expr(a, i, memo);
                    wgsl_unary(op, &a, ty)
                }
                Op::Binary(op, a, b) => {
                    let a = self.expr(a, &index(self.g.shape(a), shape, i), memo);
                    let b = self.expr(b, &index(self.g.shape(b), shape, i), memo);
                    wgsl_binary(op, &a, &b, ty)
                }
                Op::Where(cond, a, b) => {
                    let cond = self.expr(cond, &index(self.g.shape(cond), shape, i), memo);
                    let a = self.expr(a, &index(self.g.shape(a), shape, i), memo);
                    let b = self.expr(b, &index(self.g.shape(b), shape, i), memo);
                    format!("select({b}, {a}, {cond} != {ty}(0.0))")
                }
                Op::Shift(a, dy, dx) => {
                    let (rows, cols) = shape.matrix().unwrap();
                    let r = format!("u32(clamp(i32({i} / {cols}u) + {dy}, 0, {}))", rows - 1);
                    let c = format!("u32(clamp(i32({i} % {cols}u) + {dx}, 0, {}))", cols - 1);
                    self.expr(a, &format!("({r} * {cols}u + {c})"), memo)
                }
                Op::Reshape(a) => self.expr(a, i, memo),
                Op::Transpose(a) => {
                    let (rows, cols) = shape.matrix().unwrap();
                    let j = format!("(({i} % {cols}u) * {rows}u + {i} / {cols}u)");
                    self.expr(a, &j, memo)
                }
                _ => unreachable!("unpartitioned operator"),
            }
        };
        let name = format!("v{}", memo.len());
        writeln!(self.out, "  let {name} = {v};").unwrap();
        memo.insert(key, name.clone());
        name
    }
    fn function(&mut self, name: &str, x: Id, epilogue: bool) {
        let ty = if self.vector_map { "vec4<f32>" } else { "f32" };
        let extra = if epilogue { ", acc: f32" } else { "" };
        writeln!(self.out, "fn {name}(idx: u32{extra}) -> {ty} {{").unwrap();
        let v = self.expr(x, "idx", &mut HashMap::new());
        writeln!(self.out, "  return {v};\n}}").unwrap();
    }
    fn entry(&mut self, groups: u32, x: u32, y: u32) {
        self.wg = [x, y, 1];
        self.dispatch = grid(groups);
        let dx = self.dispatch[0];
        writeln!(
            self.out,
            "@compute @workgroup_size({x}, {y}, 1)
fn main(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_id) tid: vec3<u32>) {{
  let group = group_id.x + group_id.y * {dx}u;"
        )
        .unwrap();
        if groups != dx * self.dispatch[1] {
            writeln!(self.out, "  if (group >= {groups}u) {{ return; }}").unwrap();
        }
    }
    fn map(&mut self, threads: u32, lanes: u32) {
        let n = self.g.size(self.s.output) / lanes;
        self.function("apply_map", self.s.output, false);
        self.entry(n.div_ceil(threads), threads, 1);
        writeln!(
            self.out,
            "  let i = group * {threads}u + tid.x;
  if (i < {n}u) {{ result[i] = apply_map(i); }}"
        )
        .unwrap();
    }
    // Shared-memory tree. Every thread writes before the first read. All barriers
    // are outside lane-dependent branches, including the final broadcast.
    fn tree(&mut self, threads: u32, kind: Reduction, var: &str) {
        writeln!(self.out, "  scratch[tid.x] = {var};").unwrap();
        let mut step = threads / 2;
        while step > 0 {
            let term = combine(kind, "scratch[tid.x]", &format!("scratch[tid.x + {step}u]"));
            writeln!(
                self.out,
                "  workgroupBarrier();
  if (tid.x < {step}u) {{ scratch[tid.x] = {term}; }}"
            )
            .unwrap();
            step /= 2;
        }
        writeln!(
            self.out,
            "  workgroupBarrier();
  {var} = scratch[0];"
        )
        .unwrap();
    }
    fn rows(&mut self, threads: u32, parallel: bool) {
        let (x, kind, width, softmax) = match *self.g.op(self.s.core.unwrap()) {
            Op::Reduce { x, kind, width } => (x, kind, width, false),
            Op::Softmax(x) => (x, Reduction::Max, self.g.shape(x).last(), true),
            _ => unreachable!(),
        };
        let n = self.g.size(x);
        let rows = n.div_ceil(width);
        self.function("load_x", x, false);
        let (lane, step) = if parallel {
            writeln!(self.out, "var<workgroup> scratch: array<f32, {threads}>;").unwrap();
            self.entry(rows, threads, 1);
            self.out.push_str("  let row = group;\n");
            ("tid.x", threads)
        } else {
            self.entry(rows.div_ceil(threads), threads, 1);
            writeln!(
                self.out,
                "  let row = group * {threads}u + tid.x;
  if (row >= {rows}u) {{ return; }}"
            )
            .unwrap();
            ("0u", 1)
        };
        let zero = if kind == Reduction::Sum {
            "0.0"
        } else {
            "-3.4028234663852886e38"
        };
        let first = combine(kind, "value", "load_x(i)");
        writeln!(
            self.out,
            "  let start = row * {width}u;
  let stop = min(start + {width}u, {n}u);
  var value: f32 = {zero};
  for (var i = start + {lane}; i < stop; i += {step}u) {{
    value = {first};
  }}"
        )
        .unwrap();
        if parallel {
            self.tree(threads, kind, "value");
        }
        if softmax {
            writeln!(
                self.out,
                "  var total = 0.0;
  for (var i = start + {lane}; i < stop; i += {step}u) {{
    total += exp(load_x(i) - value);
  }}"
            )
            .unwrap();
            if parallel {
                self.out.push_str("  workgroupBarrier();\n"); // all lanes have read the max
                self.tree(threads, Reduction::Sum, "total");
            }
            writeln!(
                self.out,
                "  for (var i = start + {lane}; i < stop; i += {step}u) {{
    result[i] = finish_value(i, exp(load_x(i) - value) / total);
  }}"
            )
            .unwrap();
        } else if parallel {
            self.out
                .push_str("  if (tid.x == 0u) { result[row] = finish_value(row, value); }\n");
        } else {
            self.out
                .push_str("  result[row] = finish_value(row, value);\n");
        }
    }
}

fn combine(kind: Reduction, a: &str, b: &str) -> String {
    match kind {
        Reduction::Max => format!("max({a}, {b})"),
        Reduction::Sum => format!("{a} + {b}"),
    }
}

impl Code<'_> {
    fn gemm(&mut self, tile: u32, block: u32, shared: bool, vector: bool) {
        let Op::Matmul(a, b) = *self.g.op(self.s.core.unwrap()) else {
            unreachable!()
        };
        let (m, k) = self.g.shape(a).matrix().unwrap();
        let n = self.g.shape(b).last();
        let cols = if vector { 1 } else { block };
        let width = if vector { n / 4 } else { n };
        let nx = width.div_ceil(tile * cols);
        let ny = m.div_ceil(tile * block);
        let ty = if vector { "vec4<f32>" } else { "f32" };
        if !vector {
            self.function("load_a", a, false);
            self.function("load_b", b, false);
        }
        if shared {
            let len = tile * tile * block;
            writeln!(
                self.out,
                "var<workgroup> sa: array<f32, {len}>;
var<workgroup> sb: array<f32, {len}>;"
            )
            .unwrap();
        }
        self.entry(nx * ny, tile, tile);
        writeln!(
            self.out,
            "  let row = (group / {nx}u) * {}u + tid.y;
  let col = (group % {nx}u) * {}u + tid.x;",
            tile * block,
            tile * cols
        )
        .unwrap();
        if !shared {
            writeln!(
                self.out,
                "  if (row >= {m}u || col >= {width}u) {{ return; }}"
            )
            .unwrap();
        }
        for r in 0..block {
            for c in 0..cols {
                writeln!(self.out, "  var sum{r}_{c} = {ty}(0.0);").unwrap();
            }
        }
        if vector && self.vectors.contains(&a) {
            let k4 = k / 4;
            writeln!(self.out, "  for (var p = 0u; p < {k4}u; p++) {{").unwrap();
            for r in 0..block {
                let y = clamped("row", r * tile, m, tile * block);
                writeln!(self.out, "    let a{r} = arg{a}[{y} * {k4}u + p];").unwrap();
            }
            for lane in 0..4 {
                writeln!(
                    self.out,
                    "    let b{lane} = arg{b}[(p * 4u + {lane}u) * {width}u + col];"
                )
                .unwrap();
                for r in 0..block {
                    writeln!(
                        self.out,
                        "    sum{r}_0 = fma(vec4<f32>(a{r}[{lane}]), b{lane}, sum{r}_0);"
                    )
                    .unwrap();
                }
            }
        } else {
            if shared {
                writeln!(
                    self.out,
                    "  let lane = tid.y * {tile}u + tid.x;
  for (var base = 0u; base < {k}u; base += {tile}u) {{"
                )
                .unwrap();
                for i in 0..block {
                    let stride = i * tile;
                    let offset = stride * tile;
                    let left = format!("sa[lane + {offset}u]");
                    let right = format!("sb[lane + {offset}u]");
                    let lv = format!("load_a((row + {stride}u) * {k}u + base + tid.x)");
                    let rv = format!("load_b((base + tid.y) * {n}u + col + {stride}u)");
                    if m.is_multiple_of(tile * block) && k.is_multiple_of(tile) {
                        writeln!(self.out, "    {left} = {lv};").unwrap();
                    } else {
                        writeln!(
                            self.out,
                            "    if (row + {stride}u < {m}u && base + tid.x < {k}u) {{
      {left} = {lv};
    }} else {{ {left} = 0.0; }}"
                        )
                        .unwrap();
                    }
                    if n.is_multiple_of(tile * block) && k.is_multiple_of(tile) {
                        writeln!(self.out, "    {right} = {rv};").unwrap();
                    } else {
                        writeln!(
                            self.out,
                            "    if (col + {stride}u < {n}u && base + tid.y < {k}u) {{
      {right} = {rv};
    }} else {{ {right} = 0.0; }}"
                        )
                        .unwrap();
                    }
                }
                writeln!(
                    self.out,
                    "    workgroupBarrier();
    for (var p = 0u; p < {tile}u; p++) {{"
                )
                .unwrap();
            } else {
                writeln!(self.out, "  for (var p = 0u; p < {k}u; p++) {{").unwrap();
            }
            for r in 0..block {
                let stride = r * tile;
                let load = if shared {
                    format!("sa[(tid.y + {stride}u) * {tile}u + p]")
                } else {
                    let y = clamped("row", stride, m, tile * block);
                    let idx = format!("{y} * {k}u + p");
                    if vector {
                        format!("vec4<f32>(arg{a}[{idx}])")
                    } else {
                        format!("load_a({idx})")
                    }
                };
                writeln!(self.out, "      let a{r} = {load};").unwrap();
            }
            for c in 0..cols {
                let stride = c * tile;
                let load = if shared {
                    format!("sb[p * {tile}u + tid.x + {}u]", stride * tile)
                } else if vector {
                    format!("arg{b}[p * {width}u + col]")
                } else {
                    let x = clamped("col", stride, n, tile * cols);
                    format!("load_b(p * {n}u + {x})")
                };
                writeln!(self.out, "      let b{c} = {load};").unwrap();
            }
            for r in 0..block {
                for c in 0..cols {
                    writeln!(self.out, "      sum{r}_{c} = fma(a{r}, b{c}, sum{r}_{c});").unwrap();
                }
            }
            if shared {
                self.out.push_str("    }\n    workgroupBarrier();\n");
            }
        }
        self.out.push_str("  }\n");
        for r in 0..block {
            for c in 0..cols {
                let y = r * tile;
                let x = c * tile;
                writeln!(
                    self.out,
                    "  if (row + {y}u < {m}u && col + {x}u < {width}u) {{
    let i = (row + {y}u) * {width}u + col + {x}u;"
                )
                .unwrap();
                if vector {
                    let values: Vec<_> = (0..4)
                        .map(|lane| format!("finish_value(i * 4u + {lane}u, sum{r}_{c}[{lane}])"))
                        .collect();
                    writeln!(
                        self.out,
                        "    result[i] = vec4<f32>({});",
                        values.join(", ")
                    )
                    .unwrap();
                } else {
                    writeln!(self.out, "    result[i] = finish_value(i, sum{r}_{c});").unwrap();
                }
                self.out.push_str("  }\n");
            }
        }
    }
}

fn clamped(name: &str, offset: u32, limit: u32, step: u32) -> String {
    if offset == 0 {
        name.into()
    } else if limit.is_multiple_of(step) {
        format!("({name} + {offset}u)")
    } else {
        format!("min({name} + {offset}u, {}u)", limit - 1)
    }
}

pub fn lower(g: &Graph, s: &Stage, schedule: Schedule) -> Result<Kernel> {
    use Schedule::*;
    ensure!(
        s.candidates(g).contains(&schedule),
        "Schedule is incompatible with this operator or shape"
    );
    let vector_map = matches!(schedule, Map { lanes: 4, .. });
    let vectors = match schedule {
        Map { lanes: 4, .. } => s
            .inputs
            .iter()
            .copied()
            .filter(|&x| g.size(x) > 1)
            .collect(),
        GemmVec { packed_a, .. } => {
            let Op::Matmul(a, b) = *g.op(s.core.unwrap()) else {
                unreachable!()
            };
            if packed_a { vec![a, b] } else { vec![b] }
        }
        _ => vec![],
    };
    let mut out = String::new();
    for (i, &x) in s.inputs.iter().enumerate() {
        let ty = storage_type(g.size(x), vectors.contains(&x));
        writeln!(
            out,
            "@group(0) @binding({i}) var<storage, read> arg{x}: {ty};"
        )
        .unwrap();
    }
    let output = storage_type(
        g.size(s.output),
        vector_map || matches!(schedule, GemmVec { .. }),
    );
    writeln!(
        out,
        "@group(0) @binding({}) var<storage, read_write> result: {output};",
        s.inputs.len()
    )
    .unwrap();
    let mut code = Code {
        g,
        s,
        vectors,
        vector_map,
        out,
        wg: [1; 3],
        dispatch: [1; 3],
        next_index: 0,
    };
    if s.core.is_some() {
        code.function("finish_value", s.output, true);
    }
    match schedule {
        Map { threads, lanes } => code.map(threads, lanes),
        Gemm {
            tile,
            block,
            shared,
        } => code.gemm(tile, block, shared, false),
        GemmVec { tile, rows, .. } => code.gemm(tile, rows, false, true),
        SoftmaxRegisters { threads } => code.softmax_registers(threads),
        Serial { threads } => code.rows(threads, false),
        Tree { threads } => code.rows(threads, true),
    }
    code.out.push_str("}\n");
    Ok(Kernel {
        schedule,
        workgroup: code.wg,
        dispatch: code.dispatch,
        wgsl: code.out,
    })
}

fn storage_type(n: u32, vector: bool) -> String {
    if vector {
        format!("array<vec4<f32>, {}>", n / 4)
    } else {
        format!("array<f32, {n}>")
    }
}

impl Code<'_> {
    // Keep a short row in registers across both reductions, so that even a fused
    // expression feeding softmax is loaded and exponentiated only once.
    fn softmax_registers(&mut self, threads: u32) {
        let Op::Softmax(x) = *self.g.op(self.s.core.unwrap()) else {
            unreachable!()
        };
        let width = self.g.shape(x).last();
        let lanes = width.div_ceil(threads);
        self.function("load_x", x, false);
        writeln!(self.out, "var<workgroup> scratch: array<f32, {threads}>;").unwrap();
        self.entry(self.g.size(x) / width, threads, 1);
        writeln!(
            self.out,
            "  let start = group * {width}u + tid.x;
  var highest: f32 = -3.4028234663852886e38;"
        )
        .unwrap();
        for lane in 0..lanes {
            let offset = lane * threads;
            writeln!(
                self.out,
                "  var v{lane} = 0.0;
  if (tid.x + {offset}u < {width}u) {{
    v{lane} = load_x(start + {offset}u);
    highest = max(highest, v{lane});
  }}"
            )
            .unwrap();
        }
        self.tree(threads, Reduction::Max, "highest");
        self.out.push_str("  var total = 0.0;\n");
        for lane in 0..lanes {
            let offset = lane * threads;
            writeln!(
                self.out,
                "  if (tid.x + {offset}u < {width}u) {{
    v{lane} = exp(v{lane} - highest);
    total += v{lane};
  }}"
            )
            .unwrap();
        }
        self.out.push_str("  workgroupBarrier();\n");
        self.tree(threads, Reduction::Sum, "total");
        for lane in 0..lanes {
            let offset = lane * threads;
            writeln!(
                self.out,
                "  if (tid.x + {offset}u < {width}u) {{
    let i = start + {offset}u;
    result[i] = finish_value(i, v{lane} / total);
  }}"
            )
            .unwrap();
        }
    }
}
