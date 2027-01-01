//! Scene statements and shader expressions use the same lexer and precedence as tensor programs.
use super::{
    expr::{Attr, Id},
    import::Assets,
    *,
};
use crate::parser::{Token, diagnostic, is_name, lex};
use anyhow::{anyhow, bail};
use glam::{EulerRot, Quat};
use std::collections::HashMap;

#[derive(Clone)]
enum Value {
    Expr(Id),
    Text(String),
    Model(Arc<Vec<Part>>),
    Material(Arc<Material>),
}
impl Value {
    fn id(&self) -> Result<Id> {
        if let Self::Expr(id) = self {
            Ok(*id)
        } else {
            bail!("Expected a numeric or vector expression")
        }
    }
}
struct Args {
    items: Vec<(Option<String>, Value)>,
}
impl Args {
    fn bind(self, fields: &[&str]) -> Result<Bound> {
        let mut slots: Vec<Option<Value>> = vec![None; fields.len()];
        for (j, (key, val)) in self.items.into_iter().enumerate() {
            let index = if let Some(name) = key {
                fields.iter().position(|&s| s == name).ok_or_else(|| {
                    anyhow!(
                        "Unknown argument `{name}`. Available arguments are {}",
                        fields.join(", ")
                    )
                })?
            } else {
                j
            };
            ensure!(
                index < slots.len(),
                "Too many arguments. Available arguments are {}",
                fields.join(", ")
            );
            ensure!(
                slots[index].is_none(),
                "Duplicate argument `{}`",
                fields[index]
            );
            slots[index] = Some(val);
        }
        Ok(Bound(slots))
    }
    fn numeric(self) -> Result<Vec<Id>> {
        self.items
            .iter()
            .map(|(key, v)| {
                ensure!(key.is_none(), "Numeric functions take positional arguments");
                v.id()
            })
            .collect()
    }
}
struct Bound(Vec<Option<Value>>);
impl Bound {
    fn get(&self, i: usize) -> Option<&Value> {
        self.0[i].as_ref()
    }
    fn expr(&self, i: usize) -> Result<Option<Id>> {
        self.get(i).map(Value::id).transpose()
    }
    fn text(&self, i: usize) -> Result<Option<&str>> {
        match self.get(i) {
            Some(Value::Text(s)) => Ok(Some(s)),
            None => Ok(None),
            _ => bail!("Argument {} must be a double-quoted path", i + 1),
        }
    }
    fn constant(&self, g: &Graph, i: usize, dims: &[usize]) -> Result<Option<Vec4>> {
        let Some(id) = self.expr(i)? else {
            return Ok(None);
        };
        ensure!(
            dims.contains(&g.len(id)),
            "Argument {} requires dimensions {:?}, got {}",
            i + 1,
            dims,
            g.len(id)
        );
        Ok(Some(g.value(id).ok_or_else(|| {
            anyhow!("Scene parameters must be constant. Put pixel- or time-dependent expressions in a shader")
        })?))
    }
    fn scalar(&self, g: &Graph, i: usize, default: f32) -> Result<f32> {
        Ok(self.constant(g, i, &[1])?.map_or(default, |v| v.x))
    }
    fn flag(&self, g: &Graph, i: usize, default: bool) -> Result<bool> {
        let n = self.scalar(g, i, f32::from(default))?;
        ensure!(n == 0. || n == 1., "Expected true or false");
        Ok(n == 1.)
    }
    fn vec3(&self, g: &Graph, i: usize, default: Vec3) -> Result<Vec3> {
        Ok(self.constant(g, i, &[3])?.map_or(default, |v| v.truncate()))
    }
    fn rgb(&self, g: &Graph, i: usize, default: Vec3) -> Result<Vec3> {
        Ok(self
            .constant(g, i, &[1, 3])?
            .map_or(default, |v| v.truncate()))
    }
    fn rgba(&self, g: &Graph, i: usize, default: Vec4) -> Result<Vec4> {
        let Some(mut v) = self.constant(g, i, &[1, 3, 4])? else {
            return Ok(default);
        };
        if g.len(self.expr(i)?.unwrap()) != 4 {
            v.w = 1.;
        }
        Ok(v)
    }
    fn segments(&self, g: &Graph, i: usize, default: u32, min: u32, max: u32) -> Result<u32> {
        let n = self.scalar(g, i, default as f32)?;
        ensure!(
            n.fract() == 0. && (min as f32..=max as f32).contains(&n),
            "segments must be an integer from {min} to {max}"
        );
        Ok(n as u32)
    }
    fn positive(&self, g: &Graph, i: usize, default: f32) -> Result<f32> {
        let v = self.scalar(g, i, default)?;
        ensure!(
            v > 0. && v <= 1e6,
            "Model dimensions must be positive and at most 1000000"
        );
        Ok(v)
    }
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    i: usize,
    scene: &'a mut Scene,
    vars: HashMap<String, Value>,
    assets: Assets<'a>,
    index_count: usize,
}
pub(super) fn parse(
    scene: &mut Scene,
    source: &str,
    root: &Path,
    files: Option<&crate::AssetMap>,
) -> Result<()> {
    ensure!(
        source.len() <= 4 * 1024 * 1024,
        "Scene source cannot exceed 4 MiB"
    );
    let mut p = Parser {
        tokens: lex(source, true)?,
        i: 0,
        scene,
        vars: HashMap::new(),
        assets: Assets::new(root, files),
        index_count: 0,
    };
    p.program()
        .map_err(|e| diagnostic(source, p.tokens[p.i].pos, format!("{e:#}")))?;
    p.scene.graph.finish();
    Ok(())
}
impl Parser<'_> {
    fn peek(&self) -> &str {
        self.tokens[self.i].text
    }
    fn take(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        ensure!(self.take(s), "Expected `{s}`, got `{}`", self.peek());
        Ok(())
    }
    fn assignment(&self) -> bool {
        self.peek().starts_with(is_name) && self.tokens[self.i + 1].text == "="
    }
    fn program(&mut self) -> Result<()> {
        while !self.peek().is_empty() {
            if self.take(";") {
                continue;
            }
            if self.assignment() {
                let name = self.peek().to_owned();
                ensure!(
                    Attr::lookup(&name).is_none()
                        && !matches!(
                            name.as_str(),
                            "true"
                                | "false"
                                | "pi"
                                | "u"
                                | "v"
                                | "x"
                                | "y"
                                | "z"
                                | "width"
                                | "height"
                        ),
                    "`{name}` is a built-in name"
                );
                ensure!(
                    !self.vars.contains_key(&name),
                    "`{name}` is already defined. Choose a different name"
                );
                self.i += 2;
                let value = self.expr(0, 0)?;
                if matches!(name.as_str(), "vertex" | "fragment") {
                    value.id()?;
                }
                self.vars.insert(name, value);
            } else {
                let name = self.peek().to_owned();
                ensure!(
                    matches!(
                        name.as_str(),
                        "draw" | "camera" | "background" | "ambient" | "depth" | "sun" | "point"
                    ),
                    "Expected an assignment or a scene command. Try draw(sphere())"
                );
                self.i += 1;
                self.expect("(")?;
                let args = self.arguments(0)?;
                self.statement(&name, args)?;
            }
            ensure!(
                self.peek().is_empty() || self.take(";"),
                "Expected a newline after the statement"
            );
        }
        Ok(())
    }
    fn arguments(&mut self, depth: usize) -> Result<Args> {
        let mut items = vec![];
        let mut named = false;
        while !self.take(")") {
            ensure!(items.len() < 24, "Too many arguments");
            let key = if self.assignment() {
                named = true;
                let key = Some(self.peek().to_owned());
                self.i += 2;
                key
            } else {
                ensure!(!named, "Positional arguments cannot follow named arguments");
                None
            };
            items.push((key, self.expr(0, depth + 1)?));
            if !self.take(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok(Args { items })
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Value> {
        ensure!(depth < 80, "Expression is nested too deeply");
        let t = self.tokens[self.i].text;
        let mut value = if self.take("-") {
            let a = self.expr(3, depth + 1)?.id()?;
            Value::Expr(self.scene.graph.call("neg", vec![a])?)
        } else if self.take("(") {
            let e = self.expr(0, depth + 1)?;
            self.expect(")")?;
            e
        } else if self.take("[") {
            let mut ids = vec![];
            loop {
                ids.push(self.expr(0, depth + 1)?.id()?);
                ensure!(ids.len() <= 4, "A vector has at most four components");
                if !self.take(",") {
                    break;
                }
            }
            self.expect("]")?;
            ensure!(ids.len() >= 2, "A vector needs at least two components");
            let n: usize = ids.iter().map(|&id| self.scene.graph.len(id)).sum();
            ensure!(n <= 4, "A vector has at most four components");
            Value::Expr(self.scene.graph.call(&format!("vec{n}"), ids)?)
        } else if t.starts_with('"') {
            let s: String = serde_json::from_str(t)?;
            self.i += 1;
            Value::Text(s)
        } else if t.starts_with(is_name) {
            self.i += 1;
            if self.take("(") {
                let args = self.arguments(depth)?;
                self.call(t, args)?
            } else if let Some(v) = self.vars.get(t) {
                v.clone()
            } else {
                self.builtin(t).inspect_err(|_| self.i -= 1)?
            }
        } else {
            let v = t
                .parse::<f32>()
                .map_err(|_| anyhow!("Expected a number or name, got `{t}`"))?;
            self.i += 1;
            Value::Expr(self.scene.graph.number(v)?)
        };
        while self.take(".") {
            let field = self.tokens[self.i].text;
            let id = self.scene.graph.field(value.id()?, field)?;
            self.i += 1;
            value = Value::Expr(id);
        }
        let mut comparison = false;
        loop {
            let op = self.tokens[self.i].text;
            let priority = match op {
                "<" | "<=" | "==" | "!=" | ">" | ">=" => 0,
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if priority < min {
                break;
            }
            if priority == 0 {
                ensure!(!comparison, "Use parentheses to separate comparisons");
                comparison = true;
            }
            self.i += 1;
            let right = self.expr(priority + 1, depth + 1)?.id()?;
            value = Value::Expr(self.scene.graph.call(op, vec![value.id()?, right])?);
        }
        Ok(value)
    }
    fn builtin(&mut self, name: &str) -> Result<Value> {
        let g = &mut self.scene.graph;
        let id = if let Some((attr, n)) = Attr::lookup(name) {
            g.var(attr, n)?
        } else {
            match name {
                "true" => g.number(1.)?,
                "false" => g.number(0.)?,
                "pi" => g.number(std::f32::consts::PI)?,
                "width" => g.number(self.scene.size[0] as f32)?,
                "height" => g.number(self.scene.size[1] as f32)?,
                "x" | "y" | "z" => {
                    let p = g.var(Attr::Position, 3)?;
                    g.field(p, name)?
                }
                "u" | "v" => {
                    let uv = g.var(Attr::Uv, 2)?;
                    g.field(uv, if name == "u" { "x" } else { "y" })?
                }
                _ => bail!("Unknown name `{name}`"),
            }
        };
        Ok(Value::Expr(id))
    }
    fn call(&mut self, name: &str, args: Args) -> Result<Value> {
        let g = &mut self.scene.graph;
        let mesh = match name {
            "sphere" => {
                let a = args.bind(&["radius", "segments"])?;
                mesh::sphere(a.positive(g, 0, 1.)?, a.segments(g, 1, 64, 6, 512)?)?
            }
            "torus" => {
                let a = args.bind(&["radius", "tube", "segments"])?;
                mesh::torus(
                    a.positive(g, 0, 0.8)?,
                    a.positive(g, 1, 0.25)?,
                    a.segments(g, 2, 80, 6, 512)?,
                )?
            }
            "cube" => {
                let a = args.bind(&["size", "bevel", "segments"])?;
                let bevel = a.scalar(g, 1, 0.)?;
                mesh::cube(
                    a.positive(g, 0, 1.5)?,
                    bevel,
                    a.segments(g, 2, if bevel > 0. { 5 } else { 1 }, 1, 64)?,
                )?
            }
            "plane" => {
                let a = args.bind(&["size", "segments"])?;
                mesh::plane(a.positive(g, 0, 5.)?, a.segments(g, 1, 1, 1, 512)?)?
            }
            "cylinder" | "cone" => {
                let a = args.bind(&["radius", "height", "segments", "top"])?;
                let r = a.positive(g, 0, 0.75)?;
                let top = a.scalar(g, 3, if name == "cone" { 0. } else { r })?;
                ensure!(top >= 0., "top must be nonnegative");
                mesh::cylinder(
                    r,
                    top,
                    a.positive(g, 1, 1.5)?,
                    a.segments(g, 2, 64, 3, 512)?,
                )?
            }
            "triangle" => {
                let a = args.bind(&["a", "b", "c"])?;
                ensure!(
                    a.get(0).is_some() && a.get(1).is_some() && a.get(2).is_some(),
                    "triangle requires three vertices"
                );
                mesh::triangle(
                    a.vec3(g, 0, Vec3::ZERO)?,
                    a.vec3(g, 1, Vec3::ZERO)?,
                    a.vec3(g, 2, Vec3::ZERO)?,
                )?
            }
            "model" => {
                let a = args.bind(&["file", "fit"])?;
                let path = a.text(0)?.context("model requires a file path")?;
                let fit = a.scalar(g, 1, 2.)?;
                ensure!(fit >= 0., "fit must be nonnegative");
                return Ok(Value::Model(self.assets.model(path, fit)?));
            }
            "material" => {
                let a = args.bind(&[
                    "color",
                    "metal",
                    "rough",
                    "texture",
                    "emission",
                    "unlit",
                    "alpha",
                    "cutoff",
                    "blend",
                    "normal_map",
                    "orm",
                ])?;
                let mut color = a.rgba(g, 0, Vec4::ONE)?;
                color.w *= a.scalar(g, 6, 1.)?;
                let metal = a.scalar(g, 1, 0.)?;
                let rough = a.scalar(g, 2, 0.43)?;
                let cutoff = a.scalar(g, 7, 0.)?;
                ensure!(
                    [metal, rough, cutoff, color.w]
                        .iter()
                        .all(|n| (0.0..=1.0).contains(n)),
                    "metal, rough, alpha and cutoff must be between 0 and 1"
                );
                let mut map = |i| a.text(i)?.map(|path| self.assets.texture(path)).transpose();
                let orm = map(10)?;
                let m = Material {
                    color,
                    metal,
                    rough,
                    cutoff,
                    normal_scale: 1.,
                    occlusion: 1.,
                    blend: a.flag(g, 8, color.w < 1. && cutoff == 0.)?,
                    emission: a.rgb(g, 4, Vec3::ZERO)?,
                    unlit: a.flag(g, 5, false)?,
                    maps: [map(3)?, orm.clone(), map(9)?, None, orm],
                };
                return Ok(Value::Material(Arc::new(m)));
            }
            _ => return Ok(Value::Expr(g.call(name, args.numeric()?)?)),
        };
        self.assets.account(&mesh)?;
        Ok(Value::Model(Arc::new(vec![Part::new(mesh)])))
    }

    fn statement(&mut self, name: &str, args: Args) -> Result<()> {
        let s = &mut *self.scene;
        let g = &s.graph;
        match name {
            "camera" => {
                let a = args.bind(&["eye", "target", "fov", "near", "far", "up", "ortho"])?;
                let c = Camera::default();
                s.camera = Camera {
                    eye: a.vec3(g, 0, c.eye)?,
                    target: a.vec3(g, 1, c.target)?,
                    fov: a.scalar(g, 2, c.fov)?,
                    near: a.scalar(g, 3, c.near)?,
                    far: a.scalar(g, 4, c.far)?,
                    up: a.vec3(g, 5, c.up)?,
                    ortho: a.scalar(g, 6, 0.)?,
                };
            }
            "background" => {
                s.clear = args
                    .bind(&["color"])?
                    .rgba(g, 0, Vec4::ZERO)?
                    .clamp(Vec4::ZERO, Vec4::ONE);
            }
            "ambient" => {
                s.ambient = args
                    .bind(&["color"])?
                    .rgb(g, 0, Vec3::ZERO)?
                    .max(Vec3::ZERO);
            }
            "depth" => {
                s.depth = args.bind(&["enabled"])?.flag(g, 0, true)?;
            }
            "sun" | "point" => {
                ensure!(
                    s.lights.len() < MAX_LIGHTS,
                    "At most {MAX_LIGHTS} lights are supported"
                );
                let point = name == "point";
                let a = args.bind(&[if point { "at" } else { "direction" }, "power", "color"])?;
                let mut vector = a.vec3(g, 0, Vec3::new(1., 2., 1.))?;
                if !point {
                    vector = vector
                        .try_normalize()
                        .context("Sun direction must be nonzero")?;
                }
                let power = a.scalar(g, 1, if point { 14. } else { 3. })?;
                let radiance = a.rgb(g, 2, Vec3::ONE)? * power;
                ensure!(
                    power >= 0. && radiance.is_finite() && radiance.min_element() >= 0.,
                    "Light intensity and color must be finite and nonnegative"
                );
                s.lights.push(Light {
                    point,
                    vector,
                    radiance,
                });
            }
            "draw" => {
                let a = args.bind(&[
                    "model",
                    "material",
                    "at",
                    "rotate",
                    "scale",
                    "vertex",
                    "fragment",
                    "normal",
                    "varying",
                    "discard",
                    "write_depth",
                ])?;
                let parts = match a.get(0) {
                    Some(Value::Model(parts)) => parts.clone(),
                    Some(Value::Text(path)) => self.assets.model(path, 2.)?,
                    _ => bail!("The first argument to draw must be a model or path, e.g. sphere()"),
                };
                let mat = match a.get(1) {
                    None => None,
                    Some(Value::Material(m)) => Some((**m).clone()),
                    _ => {
                        let color = a.rgba(g, 1, Vec4::ONE)?;
                        ensure!(
                            (0.0..=1.).contains(&color.w),
                            "Alpha must be between 0 and 1"
                        );
                        Some(Material {
                            color,
                            blend: color.w < 1.,
                            ..Default::default()
                        })
                    }
                };
                let at = a.vec3(g, 2, Vec3::ZERO)?;
                let rot = a.vec3(g, 3, Vec3::ZERO)? * (std::f32::consts::PI / 180.);
                let scale = a.rgb(g, 4, Vec3::ONE)?;
                ensure!(
                    scale.abs().min_element() > 1e-8,
                    "Each scale component must be nonzero"
                );
                let model = Mat4::from_scale_rotation_translation(
                    scale,
                    Quat::from_euler(EulerRot::ZYX, rot.z, rot.y, rot.x),
                    at,
                );
                let stage = |i, name: &str, dims: &[usize]| -> Result<Option<Id>> {
                    let id = a
                        .expr(i)?
                        .or(self.vars.get(name).map(Value::id).transpose()?);
                    if let Some(x) = id {
                        ensure!(
                            dims.contains(&g.len(x)),
                            "{name} requires dimensions {dims:?}, got {}",
                            g.len(x)
                        );
                    }
                    Ok(id)
                };
                let vert = stage(5, "vertex", &[3, 4])?;
                let frag = stage(6, "fragment", &[1, 3, 4])?;
                let normal = a.expr(7)?;
                let varying = a.expr(8)?;
                let discard = a.expr(9)?;
                ensure!(
                    normal.is_none_or(|x| g.len(x) == 3),
                    "A custom vertex normal must be a 3D vector"
                );
                ensure!(
                    discard.is_none_or(|x| g.len(x) == 1),
                    "The discard condition must be a scalar"
                );
                let vertex = g.program(vec![vert, normal, varying], true)?;
                let fragment = g.program(vec![frag, discard], false)?;
                ensure!(
                    varying.is_some() || !fragment.uses(g, Attr::Varying),
                    "Reading varying requires varying=<vertex expression> in draw"
                );
                for part in parts.iter() {
                    self.index_count += part.mesh.indices.len();
                    ensure!(
                        s.draws.len() < MAX_DRAWS && self.index_count <= MAX_INDICES,
                        "Scene exceeds the draw or triangle limit"
                    );
                    let mut part = part.clone();
                    if let Some(m) = &mat {
                        part.material = m.clone();
                    }
                    part.transform = model * part.transform;
                    ensure!(
                        part.transform.is_finite() && part.transform.inverse().is_finite(),
                        "Model transform is not invertible"
                    );
                    ensure!(
                        !fragment.samples(g) || part.material.maps[0].is_some(),
                        "sample requires material(texture=...) or a model with a base color texture"
                    );
                    let write_depth = a.flag(g, 10, !part.material.blend)?;
                    s.draws.push(Draw {
                        #[cfg(feature = "native")]
                        slot: s.draws.len(),
                        part,
                        vertex: vertex.clone(),
                        fragment: fragment.clone(),
                        write_depth,
                    });
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}
