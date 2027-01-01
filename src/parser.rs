//! A newline-delimited expression language. No host-language eval.
use crate::{ir::*, render::PixelEnv};
use anyhow::{Result, anyhow, bail, ensure};
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) text: &'a str,
    pub(crate) pos: usize,
}

pub(crate) fn diagnostic(src: &str, pos: usize, msg: impl std::fmt::Display) -> anyhow::Error {
    let start = src[..pos].rfind('\n').map_or(0, |x| x + 1);
    let line = src[..start].bytes().filter(|c| *c == b'\n').count() + 1;
    let col = src[start..pos].chars().count();
    let content = src[start..].lines().next().unwrap_or("");
    anyhow!(
        "{line}:{}  {msg}\n  {content}\n  {}^",
        col + 1,
        " ".repeat(col)
    )
}

pub(crate) fn lex(src: &str, scene: bool) -> Result<Vec<Token<'_>>> {
    let mut tokens = vec![];
    let mut it = src.char_indices().peekable();
    let mut depth = 0_u32;
    while let Some((pos, c)) = it.next() {
        match c {
            '"' if scene => {
                let mut closed = false;
                while let Some((_, ch)) = it.next() {
                    match ch {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            it.next();
                        }
                        '\n' => break,
                        _ => {}
                    }
                }
                if !closed {
                    return Err(diagnostic(src, pos, "Missing closing double quote"));
                }
            }
            '.' if scene && !it.peek().is_some_and(|(_, c)| c.is_ascii_digit()) => {}
            '#' => {
                while it.next_if(|&(_, c)| c != '\n').is_some() {}
                continue;
            }
            '\n' | ';' if depth == 0 => {
                if !matches!(tokens.last(), Some(Token { text: ";", .. })) {
                    tokens.push(Token { text: ";", pos });
                }
                continue;
            }
            _ if c.is_whitespace() => continue,
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            '=' | '>' | '<' | '!' => {
                it.next_if(|&(_, c)| c == '=');
            }
            '+' | '-' | '*' | '/' | '@' | ',' => {}
            _ if is_name(c) => {
                while it
                    .next_if(|&(_, c)| c == '_' || c.is_alphanumeric())
                    .is_some()
                {}
            }
            '0'..='9' | '.' => {
                while it.next_if(|&(_, c)| c.is_ascii_digit()).is_some() {}
                if c != '.' && it.next_if(|&(_, c)| c == '.').is_some() {
                    while it.next_if(|&(_, c)| c.is_ascii_digit()).is_some() {}
                }
                if it.next_if(|&(_, c)| matches!(c, 'e' | 'E')).is_some() {
                    it.next_if(|&(_, c)| matches!(c, '+' | '-'));
                    while it.next_if(|&(_, c)| c.is_ascii_digit()).is_some() {}
                }
            }
            _ => return Err(diagnostic(src, pos, format!("Unexpected character {c:?}"))),
        }
        let end = it.peek().map_or(src.len(), |p| p.0);
        tokens.push(Token {
            text: &src[pos..end],
            pos,
        });
    }
    tokens.push(Token {
        text: "",
        pos: src.len(),
    });
    Ok(tokens)
}

pub(crate) fn is_name(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token<'a>>,
    i: usize,
    shapes: &'a Shapes,
    vars: HashMap<&'a str, Id>,
    graph: Builder,
    pixel: Option<PixelEnv>,
}

impl<'a> Parser<'a> {
    fn token(&self) -> Token<'a> {
        self.tokens[self.i]
    }
    fn at(&self, t: &str) -> bool {
        self.token().text == t
    }
    fn take(&mut self, t: &str) -> bool {
        let yes = self.at(t);
        if yes {
            self.i += 1;
        }
        yes
    }
    fn expect(&mut self, t: &str) -> Result<()> {
        ensure!(self.take(t), "Expected `{t}`, got `{}`", self.token().text);
        Ok(())
    }
    fn program(&mut self) -> Result<Id> {
        let mut last = None;
        while !self.at("") {
            if self.take(";") {
                continue;
            }
            let name = self.token().text;
            let assignment = name.starts_with(is_name) && self.tokens[self.i + 1].text == "=";
            if assignment {
                ensure!(
                    !self.vars.contains_key(name),
                    "Name `{name}` is already defined. Choose a different name for the new result"
                );
                self.i += 2;
            }
            let id = if assignment && self.at("input") && self.tokens[self.i + 1].text == "(" {
                ensure!(
                    self.pixel.is_none(),
                    "Use image and image2 to access pictures directly in render mode"
                );
                self.i += 2;
                let shape = self.dims()?;
                if let Some(s) = self.shapes.get(name) {
                    ensure!(
                        s == &shape,
                        "Input {name} was declared with shape {:?}, but the data has shape {:?}",
                        shape.dims(),
                        s.dims()
                    );
                }
                self.graph.add(Op::Input(name.into()), shape)?
            } else {
                self.expr(0, 0)?
            };
            if assignment {
                self.vars.insert(name, id);
            }
            last = Some(id);
            ensure!(
                self.at("") || self.take(";"),
                "Expected a newline after the expression, got `{}`",
                self.token().text
            );
        }
        last.ok_or_else(|| {
            if self.pixel.is_some() {
                anyhow!("Empty picture program. Try rgb(u, v, 0.5)")
            } else {
                anyhow!("Empty program. Try relu([-1, 2, 3])")
            }
        })
    }
    fn dims(&mut self) -> Result<Shape> {
        let mut dims = vec![];
        if !self.take(")") {
            loop {
                let n = self
                    .token()
                    .text
                    .parse::<u32>()
                    .map_err(|_| anyhow!("Dimensions must be positive integers"))?;
                self.i += 1;
                dims.push(n);
                if !self.take(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        Shape::new(dims)
    }
    fn numeric(&mut self) -> Result<f32> {
        let n = self
            .token()
            .text
            .parse::<f32>()
            .map_err(|_| anyhow!("Expected a valid number"))?;
        ensure!(n.is_finite(), "Number is outside the finite f32 range");
        self.i += 1;
        Ok(n)
    }
    fn array(&mut self, depth: usize, out: &mut Vec<u32>) -> Result<Vec<u32>> {
        if !self.take("[") {
            let sign = if self.take("-") { -1.0 } else { 1.0 };
            out.push((sign * self.numeric()?).to_bits());
            return Ok(vec![]);
        }
        ensure!(
            depth < MAX_RANK,
            "An array can have at most {MAX_RANK} dimensions"
        );
        ensure!(!self.at("]"), "Arrays cannot be empty");
        let shape = self.array(depth + 1, out)?;
        let mut len = 1;
        while self.take(",") && !self.at("]") {
            ensure!(
                shape == self.array(depth + 1, out)?,
                "Array rows must have the same shape"
            );
            len += 1;
        }
        self.expect("]")?;
        Ok([vec![len], shape].concat())
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Id> {
        ensure!(
            depth < 96,
            "Parentheses or function calls are nested too deeply"
        );
        let t = self.token().text;
        let mut x = if self.take("-") {
            let x = self.expr(3, depth + 1)?;
            self.graph.unary(Unary::Neg, x)?
        } else if self.take("(") {
            let x = self.expr(0, depth + 1)?;
            self.expect(")")?;
            x
        } else if self.at("[") {
            ensure!(
                self.pixel.is_none(),
                "Use rgb or rgba to construct colors in render mode"
            );
            let mut values = vec![];
            let shape = Shape::new(self.array(0, &mut values)?)?;
            self.graph.add(Op::Literal(values), shape)?
        } else if t.starts_with(is_name) {
            self.i += 1;
            if self.take("(") {
                self.call(t, depth + 1)?
            } else if let Some(&v) = self.vars.get(t) {
                v
            } else if let Some(s) = self.shapes.get(t) {
                let id = self.graph.add(Op::Input(t.into()), s.clone())?;
                self.vars.insert(t, id);
                id
            } else {
                self.i -= 1;
                ensure!(
                    self.pixel.is_none(),
                    "Unknown name `{t}`. Available inputs include x, y, u, v, width, height, image and image2"
                );
                bail!(
                    "Unknown name `{t}`. Declare {t} = input(...) or supply data with the same name"
                );
            }
        } else if t.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            let n = self.numeric()?;
            self.graph.number(n)?
        } else {
            bail!("Expected an expression here");
        };
        let mut compared = false;
        loop {
            let op = self.token().text;
            let p = match op {
                "<" | "<=" | ">" | ">=" | "==" | "!=" => 0,
                "+" | "-" => 1,
                "*" | "/" | "@" => 2,
                _ => break,
            };
            if p < min {
                break;
            }
            if p == 0 {
                ensure!(
                    !compared,
                    "Chained comparisons are ambiguous. Use parentheses, e.g. (0 < x) * (x < 1)"
                );
                compared = true;
            }
            let operator = self.i;
            self.i += 1;
            let y = self.expr(p + 1, depth + 1)?;
            x = match op {
                "<" => self.graph.binary(Binary::Lt, x, y),
                ">" => self.graph.binary(Binary::Gt, x, y),
                "<=" => self.graph.binary(Binary::Le, x, y),
                ">=" => self.graph.binary(Binary::Ge, x, y),
                "==" => self.graph.binary(Binary::Eq, x, y),
                "!=" => self.graph.binary(Binary::Ne, x, y),
                "@" if self.pixel.is_some() => {
                    bail!("Matrix multiplication is unavailable in render mode")
                }
                "@" => self.graph.matmul(x, y),
                "+" => self.graph.binary(Binary::Add, x, y),
                "-" => self.graph.binary(Binary::Sub, x, y),
                "*" => self.graph.binary(Binary::Mul, x, y),
                "/" => self.graph.binary(Binary::Div, x, y),
                _ => unreachable!(),
            }
            .inspect_err(|_| self.i = operator)?;
        }
        Ok(x)
    }
    fn offset(&mut self) -> Result<i32> {
        self.expect(",")?;
        let sign = if self.take("-") { -1 } else { 1 };
        let n = self
            .token()
            .text
            .parse::<i32>()
            .map_err(|_| anyhow!("Offset must be an integer"))?;
        ensure!(n <= MAX_ELEMENTS as i32, "Offset is too large");
        self.i += 1;
        Ok(sign * n)
    }
    fn call(&mut self, name: &str, depth: usize) -> Result<Id> {
        use Unary::*;
        if let Some(env) = self.pixel
            && !matches!(
                name,
                "where"
                    | "clamp"
                    | "min"
                    | "max"
                    | "abs"
                    | "relu"
                    | "sqrt"
                    | "exp"
                    | "log"
                    | "tanh"
                    | "sigmoid"
                    | "sin"
                    | "cos"
                    | "floor"
                    | "ceil"
            )
        {
            let mut args = vec![];
            if !self.take(")") {
                loop {
                    ensure!(args.len() < 5, "Too many arguments to `{name}`");
                    args.push(self.expr(0, depth)?);
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect(")")?;
            }
            return env.call(&mut self.graph, name, &args);
        }
        if name == "arange" {
            let s = self.dims()?;
            ensure!(s.dims().len() == 1, "arange takes exactly one length");
            return self.graph.add(Op::Arange, s);
        }
        ensure!(
            name != "input",
            "Declare each input separately, e.g. x = input(128)"
        );
        let x = self.expr(0, depth)?;
        if name == "shift" {
            let dy = self.offset()?;
            let dx = self.offset()?;
            self.expect(")")?;
            let shape = self.graph.shape(x).clone();
            shape.matrix()?;
            return self.graph.add(Op::Shift(x, dy, dx), shape);
        }
        if matches!(name, "where" | "clamp") {
            self.expect(",")?;
            let y = self.expr(0, depth)?;
            self.expect(",")?;
            let z = self.expr(0, depth)?;
            self.expect(")")?;
            if name == "clamp" {
                let v = self.graph.binary(Binary::Max, x, y)?;
                return self.graph.binary(Binary::Min, v, z);
            }
            let s = self
                .graph
                .shape(x)
                .broadcast(self.graph.shape(y))?
                .broadcast(self.graph.shape(z))?;
            return self.graph.add(Op::Where(x, y, z), s);
        }
        if name == "reshape" {
            self.expect(",")?;
            let s = self.dims()?;
            ensure!(
                s.size() == self.graph.shape(x).size(),
                "reshape must preserve the element count"
            );
            return self.graph.add(Op::Reshape(x), s);
        }
        let y = if self.take(",") {
            Some(self.expr(0, depth)?)
        } else {
            None
        };
        self.expect(")")?;
        if let Some(y) = y {
            return match name {
                "max" => self.graph.binary(Binary::Max, x, y),
                "min" => self.graph.binary(Binary::Min, x, y),
                _ => bail!("Function `{name}` does not accept two arguments"),
            };
        }
        let op = match name {
            "abs" => Abs,
            "relu" => Relu,
            "sqrt" => Sqrt,
            "exp" => Exp,
            "log" => Log,
            "tanh" => Tanh,
            "sigmoid" => Sigmoid,
            "sin" => Sin,
            "cos" => Cos,
            "floor" => Floor,
            "ceil" => Ceil,
            "max" if self.pixel.is_some() => bail!("max takes two arguments"),
            "sum" | "mean" | "max" | "rowsum" | "rowmean" | "rowmax" => {
                let kind = if name.ends_with("max") {
                    Reduction::Max
                } else {
                    Reduction::Sum
                };
                return self
                    .graph
                    .reduce(x, kind, name.starts_with("row"), name.ends_with("mean"));
            }
            "transpose" => {
                let (m, n) = self.graph.shape(x).matrix()?;
                return self.graph.add(Op::Transpose(x), Shape::new([n, m])?);
            }
            "softmax" => {
                let shape = self.graph.shape(x).clone();
                ensure!(
                    !shape.dims().is_empty(),
                    "softmax requires at least one dimension"
                );
                return self.graph.add(Op::Softmax(x), shape);
            }
            "min" => bail!("min takes two arguments"),
            _ => bail!("Unknown function `{name}`"),
        };
        self.graph.unary(op, x)
    }
}

pub fn compile(source: &str, shapes: &Shapes) -> Result<Graph> {
    parse(source, shapes, None)
}

pub(crate) fn compile_pixel(source: &str, size: [u32; 2]) -> Result<Graph> {
    parse(source, &Shapes::new(), Some(size))
}

fn parse(source: &str, shapes: &Shapes, size: Option<[u32; 2]>) -> Result<Graph> {
    ensure!(
        source.len() <= 4 * 1024 * 1024,
        "Source exceeds 4 MiB. Pass large arrays through input buffers"
    );
    let mut p = Parser {
        source,
        tokens: lex(source, false)?,
        i: 0,
        shapes,
        vars: HashMap::new(),
        graph: Builder::default(),
        pixel: None,
    };
    if let Some(size) = size {
        p.pixel = Some(PixelEnv::new(&mut p.graph, &mut p.vars, size)?);
    }
    match p.program() {
        Ok(output) => Ok(p.graph.finish(output)),
        Err(e) => Err(diagnostic(p.source, p.token().pos, e)),
    }
}
