//! Independent scalar reference, also used on machines without compute support.
use crate::ir::*;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub fn parse_data(json: &str) -> Result<(Shapes, Data)> {
    fn flatten(v: &Value, depth: usize, buf: &mut Vec<f32>) -> Result<Vec<u32>> {
        if let Some(a) = v.as_array() {
            ensure!(
                !a.is_empty() && depth < MAX_RANK,
                "Input must be a scalar or a nonempty array of rank 1 to {MAX_RANK}"
            );
            let dims = flatten(&a[0], depth + 1, buf)?;
            for child in &a[1..] {
                ensure!(
                    dims == flatten(child, depth + 1, buf)?,
                    "Array rows must have the same shape"
                );
            }
            Ok([vec![a.len() as u32], dims].concat())
        } else {
            let x = v.as_f64().context("Expected a number or array")? as f32;
            ensure!(x.is_finite(), "Input value is outside the f32 range");
            buf.push(x);
            Ok(vec![])
        }
    }
    let v: Value = serde_json::from_str(json)?;
    let (mut shapes, mut data) = (Shapes::new(), Data::new());
    for (name, value) in v
        .as_object()
        .context("Expected a JSON object mapping input names to arrays or scalars")?
    {
        let mut values = vec![];
        let dims = flatten(value, 0, &mut values).with_context(|| format!("Input {name}"))?;
        shapes.insert(name.clone(), Shape::new(dims)?);
        data.insert(name.clone(), values);
    }
    Ok((shapes, data))
}

pub fn demo_data(g: &Graph) -> Data {
    let mut seed = 123456789_u32;
    g.inputs()
        .into_iter()
        .map(|(name, shape)| {
            let data = (0..shape.size())
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed >> 8) as f32 / 8388608.0 - 1.0
                })
                .collect();
            (name, data)
        })
        .collect()
}

pub(crate) fn unary(op: Unary, x: f32) -> f32 {
    use Unary::*;
    match op {
        Neg => -x,
        Relu => x.max(0.),
        Abs => x.abs(),
        Sqrt => x.sqrt(),
        Exp => x.exp(),
        Log => x.ln(),
        Tanh => x.tanh(),
        Sigmoid => 1. / (1. + (-x).exp()),
        Sin => x.sin(),
        Cos => x.cos(),
        Floor => x.floor(),
        Ceil => x.ceil(),
    }
}

pub(crate) fn binary(op: Binary, x: f32, y: f32) -> f32 {
    use Binary::*;
    match op {
        Add => x + y,
        Sub => x - y,
        Mul => x * y,
        Div => x / y,
        Min => x.min(y),
        Max => x.max(y),
        Lt => f32::from(x < y),
        Le => f32::from(x <= y),
        Gt => f32::from(x > y),
        Ge => f32::from(x >= y),
        Eq => f32::from(x == y),
        Ne => f32::from(x != y),
    }
}

pub(crate) fn input(op: &Op, data: &Data) -> Vec<f32> {
    match op {
        Op::Input(name) => data[name].clone(),
        Op::Literal(bits) => bits.iter().copied().map(f32::from_bits).collect(),
        _ => unreachable!(),
    }
}

pub fn cpu(g: &Graph, data: &Data) -> Result<Vec<f32>> {
    evaluate(g, data, |_, _| {})
}

pub(crate) fn evaluate(
    g: &Graph,
    data: &Data,
    mut observe: impl FnMut(Id, &[f32]),
) -> Result<Vec<f32>> {
    g.validate_data(data)?;
    let mut values: Vec<Vec<f32>> = vec![vec![]; g.nodes.len()];
    let mut uses = vec![0; g.nodes.len()];
    for (id, &live) in g.live.iter().enumerate() {
        if live {
            for child in g.op(id).children() {
                uses[child] += 1;
            }
        }
    }
    for (id, &live) in g.live.iter().enumerate() {
        if !live {
            continue;
        }
        let shape = g.shape(id);
        let n = shape.size();
        let out = match *g.op(id) {
            Op::Input(_) | Op::Literal(_) => input(g.op(id), data),
            Op::Const(bits) => vec![f32::from_bits(bits)],
            Op::Pixel(_) => unreachable!("pixel operations use the image evaluator"),
            Op::Arange => (0..n).map(|v| v as f32).collect(),
            Op::Unary(op, a) => values[a].iter().map(|&x| unary(op, x)).collect(),
            Op::Binary(_, a, b) | Op::Where(a, b, _) => {
                let lookup = |x| {
                    let s = g.shape(x);
                    let strides = s.strides_from(shape);
                    let array = &values[x];
                    move |i: u32| {
                        let idx = if s.size() == n {
                            i
                        } else {
                            strides
                                .iter()
                                .map(|&(from, to, len)| (i / to % len) * from)
                                .sum()
                        };
                        array[idx as usize]
                    }
                };
                let (a, b) = (lookup(a), lookup(b));
                if let Op::Where(_, _, c) = *g.op(id) {
                    let c = lookup(c);
                    (0..n)
                        .map(|i| if a(i) != 0. { b(i) } else { c(i) })
                        .collect()
                } else {
                    let Op::Binary(op, ..) = *g.op(id) else {
                        unreachable!()
                    };
                    (0..n).map(|i| binary(op, a(i), b(i))).collect()
                }
            }
            Op::Shift(x, dy, dx) => {
                let (rows, cols) = shape.matrix()?;
                (0..n)
                    .map(|i| {
                        let r = ((i / cols) as i32 + dy).clamp(0, rows as i32 - 1) as u32;
                        let c = ((i % cols) as i32 + dx).clamp(0, cols as i32 - 1) as u32;
                        values[x][(r * cols + c) as usize]
                    })
                    .collect()
            }
            Op::Reshape(a) => values[a].clone(),
            Op::Transpose(a) => {
                let (rows, cols) = shape.matrix()?;
                (0..n)
                    .map(|i| values[a][((i % cols) * rows + i / cols) as usize])
                    .collect()
            }
            Op::Matmul(a, b) => {
                let (m, k) = g.shape(a).matrix()?;
                let n = shape.last() as usize;
                let mut y = Vec::with_capacity(shape.size() as usize);
                for i in 0..m as usize {
                    let mut row = vec![0_f64; n];
                    for p in 0..k as usize {
                        let left = f64::from(values[a][i * k as usize + p]);
                        for (v, &right) in row.iter_mut().zip(&values[b][p * n..(p + 1) * n]) {
                            *v += left * f64::from(right);
                        }
                    }
                    y.extend(row.into_iter().map(|v| v as f32));
                }
                y
            }
            Op::Reduce { x, kind, width } => values[x]
                .chunks(width as usize)
                .map(|row| match kind {
                    Reduction::Sum => row.iter().map(|&v| f64::from(v)).sum::<f64>() as f32,
                    Reduction::Max => row.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                })
                .collect(),
            Op::Softmax(a) => {
                let mut out = Vec::with_capacity(n as usize);
                for row in values[a].chunks(shape.last() as usize) {
                    let m = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    let exp = |v: f32| f64::from(v - m).exp();
                    let sum = row.iter().map(|&v| exp(v)).sum::<f64>();
                    out.extend(row.iter().map(|&v| (exp(v) / sum) as f32));
                }
                out
            }
        };
        ensure!(
            out.iter().all(|v| v.is_finite()),
            "Node {id} produced a non-finite result. Check the inputs and function domains"
        );
        observe(id, &out);
        values[id] = out;
        for x in g.op(id).children() {
            uses[x] -= 1;
            if uses[x] == 0 {
                values[x] = vec![];
            }
        }
    }
    Ok(std::mem::take(&mut values[g.output]))
}

pub fn compare(actual: &[f32], expected: &[f32]) -> Result<f32> {
    ensure!(actual.len() == expected.len(), "Output lengths differ");
    let mut max_error = 0.0_f32;
    for (i, (&a, &e)) in actual.iter().zip(expected).enumerate() {
        let diff = (a - e).abs();
        ensure!(
            a.is_finite() && e.is_finite() && diff <= 2e-4 + 3e-4 * e.abs(),
            "Mismatch at index {i}, got {a}, expected {e}, absolute error {diff}"
        );
        max_error = max_error.max(diff);
    }
    Ok(max_error)
}
