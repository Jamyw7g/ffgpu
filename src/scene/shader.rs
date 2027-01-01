//! Specialize material paths, prune unused expressions, and share stage pairs between draws.
use super::{
    expr::{Attr, Id, Node, Op},
    *,
};
use crate::{Target, backend::translate_shader};
use naga::ShaderStage;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

const SHARED: &str = include_str!("shared.wgsl");
pub(super) const FULLSCREEN: &str = include_str!("../render/fullscreen.wgsl");

pub(super) fn resolve_shader(grid: u32, gl: bool) -> String {
    include_str!("resolve.wgsl")
        .replace("$GRID", &grid.to_string())
        .replace(
            "$DEPTH_TYPE",
            if gl {
                "texture_2d<f32>"
            } else {
                "texture_depth_2d"
            },
        )
        .replace("$DEPTH_CHANNEL", if gl { ".r" } else { "" })
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) struct Features {
    pub lit: bool,
    pub maps: [bool; 5],
}
impl Features {
    pub fn new(d: &Draw, g: &Graph) -> Self {
        let f = &d.fragment;
        let lit = !d.part.material.unlit && (f.roots[0].is_none() || f.uses(g, Attr::Shaded));
        let mut maps = d.part.material.maps.each_ref().map(Option::is_some);
        if !lit {
            maps[1] = false;
            maps[2] &= f.uses(g, Attr::Normal);
            maps[3] = false;
            maps[4] = false;
        }
        Self { lit, maps }
    }
}
#[derive(PartialEq, Eq)]
pub(super) struct Pair {
    pub vertex: String,
    pub fragment: String,
    pub maps: [bool; 5],
}
#[derive(PartialEq, Eq)]
pub(super) struct Shaders {
    pub pairs: Vec<Pair>,
    pub ids: Vec<usize>,
}
impl Scene {
    pub(super) fn shaders(&self) -> Shaders {
        self.shaders_for(true)
    }
    pub(super) fn shaders_for(&self, specialized: bool) -> Shaders {
        let mut ids = Vec::with_capacity(self.draws.len());
        let mut pairs = vec![];
        let mut cache = HashMap::new();
        for d in &self.draws {
            let modes = Features::new(d, &self.graph);
            let id = cache
                .entry((&d.vertex, &d.fragment, modes))
                .or_insert_with(|| {
                    let index = pairs.len();
                    pairs.push(Pair {
                        vertex: vertex(&self.graph, &d.vertex),
                        fragment: fragment(
                            &self.graph,
                            &d.fragment,
                            modes,
                            specialized.then_some(&self.lights),
                        ),
                        maps: modes.maps,
                    });
                    index
                });
            ids.push(*id);
        }
        Shaders { pairs, ids }
    }
    pub fn info(&self) -> SceneInfo {
        let shaders = self.shaders();
        self.describe(&shaders)
    }
    pub(super) fn describe(&self, shaders: &Shaders) -> SceneInfo {
        let mut textures = HashSet::new();
        let mut vertices = 0;
        let mut triangles = 0;
        let mut custom_vertices = 0;
        let mut custom_fragments = 0;
        for (d, &id) in self.draws.iter().zip(&shaders.ids) {
            for (map, keep) in d.part.material.maps.iter().zip(shaders.pairs[id].maps) {
                if let Some(tex) = map
                    && keep
                {
                    textures.insert(Arc::as_ptr(tex));
                }
            }
            vertices += d.part.mesh.vertices.len();
            triangles += d.part.mesh.indices.len() / 3;
            custom_vertices += usize::from(!d.vertex.ops.is_empty());
            custom_fragments += usize::from(!d.fragment.ops.is_empty());
        }
        SceneInfo {
            size: self.size,
            samples_per_pixel: self.samples_per_pixel(),
            raster_size: self.raster_size(),
            draws: self.draws.len(),
            triangles,
            vertices,
            lights: self.lights.len(),
            depth: self.depth,
            textures: textures.len(),
            shader_pairs: shaders.pairs.len(),
            custom_vertices,
            custom_fragments,
            folded: self.graph.folded,
            common: self.graph.common,
        }
    }
    /// Generate and validate both graphics stages for every supported target.
    pub fn check(&self) -> Result<()> {
        if self.grid > 1 {
            translate_shader(FULLSCREEN, ShaderStage::Vertex, &Target::ALL)?;
            crate::backend::translate_graphics_stage(
                &resolve_shader(self.grid, false),
                ShaderStage::Fragment,
                Some(&resolve_shader(self.grid, true)),
                &Target::ALL,
            )
            .context("Supersampling resolve")?;
        }
        for (i, pair) in self.shaders().pairs.iter().enumerate() {
            translate_shader(&pair.vertex, ShaderStage::Vertex, &Target::ALL)
                .with_context(|| format!("Vertex program {i}"))?;
            translate_shader(&pair.fragment, ShaderStage::Fragment, &Target::ALL)
                .with_context(|| format!("Fragment program {i}"))?;
        }
        Ok(())
    }
}
fn ty(n: usize) -> &'static str {
    ["", "f32", "vec2f", "vec3f", "vec4f"][n]
}

fn expression(g: &Graph, n: &Node, id: &impl Fn(Id) -> String) -> String {
    let t = ty(n.lanes);
    let name = match &n.op {
        Op::Const(bits) => {
            let args: Vec<_> = bits[..n.lanes]
                .iter()
                .map(|&b| format!("{:?}", f32::from_bits(b)))
                .collect();
            return format!("{t}({})", args.join(", "));
        }
        Op::Var(attr) => return format!("a_{}", attr.name()),
        Op::Field(indices) => {
            let a = id(n.args[0]);
            if g.len(n.args[0]) == 1 {
                return format!("{t}({a})");
            }
            let swizzle: String = indices.iter().map(|&i| b"xyzw"[i] as char).collect();
            return format!("{a}.{swizzle}");
        }
        Op::Call(name) => name.as_str(),
    };
    if name.starts_with("vec") {
        let args: Vec<_> = n.args.iter().map(|&i| id(i)).collect();
        return format!("{t}({})", args.join(", "));
    }
    let args: Vec<_> = n
        .args
        .iter()
        .map(|&i| {
            let v = id(i);
            if n.lanes > 1 && g.len(i) == 1 {
                format!("{t}({v})")
            } else {
                v
            }
        })
        .collect();
    let a = &args[0];
    let b = args.get(1).map_or("", String::as_str);
    match name {
        "neg" => format!("-{a}"),
        "+" | "-" | "*" | "/" => format!("{a} {name} {b}"),
        "<" | "<=" | ">" | ">=" | "==" | "!=" => {
            format!("select({t}(0.0), {t}(1.0), {a} {name} {b})")
        }
        "where" => format!("select({}, {b}, {a} != {t}(0.0))", args[2]),
        "saturate" => format!("clamp({a}, {t}(0.0), {t}(1.0))"),
        "clamp" => format!("min(max({a}, {b}), {})", args[2]),
        "normalize" => format!("{a} * inverseSqrt(max(dot({a}, {a}), 1e-16))"),
        "project" => format!("cfg.vp * (cfg.model * vec4f({a}, 1.0))"),
        "sample" => format!("fetch0({a})"),
        "mix" => format!("{a} + ({b} - {a}) * {}", args[2]),
        _ => format!("{name}({})", args.join(", ")),
    }
}
fn emit(src: &mut String, g: &Graph, p: &Program) -> Vec<Option<String>> {
    let live: HashMap<_, _> = p
        .ops
        .iter()
        .copied()
        .enumerate()
        .map(|(i, key)| (key, i))
        .collect();
    let id = |i: Id| format!("s{}", live[&i]);
    for &i in &p.ops {
        let n = &g.nodes[i];
        writeln!(
            src,
            "    let {}: {} = {};",
            id(i),
            ty(n.lanes),
            expression(g, n, &id)
        )
        .unwrap();
    }
    p.roots.iter().map(|r| r.map(id)).collect()
}

fn vertex(g: &Graph, p: &Program) -> String {
    let mut src = SHARED.to_string();
    src.push_str(
        r#"
@vertex
fn main(@location(0) a_position: vec3f,
        @location(1) a_normal: vec3f,
        @location(2) a_uv: vec2f,
        @location(3) a_color: vec4f,
        @location(4) in_tangent: vec4f) -> RasterData {
    let a_eye = cfg.eye_time.xyz;
    let a_time = cfg.eye_time.w;
"#,
    );
    let roots = emit(&mut src, g, p);
    let raw = p.roots[0].is_some_and(|id| g.len(id) == 4);
    let pos = if raw {
        "a_position"
    } else {
        roots[0].as_deref().unwrap_or("a_position")
    };
    let clip = if raw {
        roots[0].as_deref().unwrap()
    } else {
        "cfg.vp * world4"
    };
    let normal = roots[1].as_deref().unwrap_or("a_normal");
    let custom = if let Some(id) = p.roots[2] {
        let padding = ", 0.0".repeat(4 - g.len(id));
        format!("vec4f({}{padding})", roots[2].as_ref().unwrap())
    } else {
        "vec4f(0.0)".into()
    };
    writeln!(
        src,
        r#"    let world4 = cfg.model * vec4f({pos}, 1.0);
    let world_n = unit3((cfg.normals * vec4f({normal}, 0.0)).xyz);
    let world_t = unit3((cfg.model * vec4f(in_tangent.xyz, 0.0)).xyz);
    return RasterData({clip}, {pos}, world4.xyz, world_n, a_uv, a_color,
        vec4f(world_t, in_tangent.w * cfg.extra.z), {custom});
}}"#
    )
    .unwrap();
    src
}

fn texture(src: &mut String, i: usize, specialized: bool) {
    // Explicit filtering keeps the resource ABI sampler-free across all targets.
    let binding = i + 1;
    // fract(uv)*size - 0.5 has exactly one possible out-of-range texel on each side.
    // Scalar integer selects also work on desktop GLSL 4.10 without EXT_shader_integer_mix.
    let wrap = if specialized {
        r#"let raw = vec2i(floor(coord));
    let a = vec2i(select(raw.x, raw.x + dims.x, raw.x < 0), select(raw.y, raw.y + dims.y, raw.y < 0));
    let next_texel = raw + vec2i(1);
    let b = vec2i(select(next_texel.x, 0, next_texel.x >= dims.x), select(next_texel.y, 0, next_texel.y >= dims.y));"#
    } else {
        r#"let a = (vec2i(floor(coord)) + dims) % dims;
    let b = (a + vec2i(1)) % dims;"#
    };
    writeln!(
        src,
        r#"
@group(0) @binding({binding}) var tex{i}: texture_2d<f32>;
fn fetch{i}(uv: vec2f) -> vec4f {{
    let dims = vec2i(textureDimensions(tex{i}));
    let coord = fract(uv) * vec2f(dims) - vec2f(0.5);
    let f = fract(coord);
    {wrap}
    let top = mix(textureLoad(tex{i}, a, 0), textureLoad(tex{i}, vec2i(b.x, a.y), 0), f.x);
    let bottom = mix(textureLoad(tex{i}, vec2i(a.x, b.y), 0), textureLoad(tex{i}, b, 0), f.x);
    return mix(top, bottom, f.y);
}}"#
    )
    .unwrap();
}

fn lighting(lights: Option<&[Light]>) -> String {
    let body = include_str!("direct.wgsl");
    let mut calc = String::new();
    if let Some(lights) = lights {
        for (i, light) in lights.iter().enumerate() {
            let delta = if light.point {
                "source.xyz - p"
            } else {
                "source.xyz"
            };
            let step = body
                .replace("[i]", &format!("[{i}]"))
                .replace("source.xyz - source.w*p", delta);
            writeln!(calc, "{{\n{step}    }}").unwrap();
        }
    } else {
        writeln!(
            calc,
            "for (var i=0u; i<u32(cfg.ambient.w); i++) {{\n{body}    }}"
        )
        .unwrap();
    }
    include_str!("lighting.wgsl").replace("/*lights*/", &calc)
}

fn fragment(g: &Graph, p: &Program, f: Features, lights: Option<&[Light]>) -> String {
    let mut src = SHARED.to_string();
    for (i, &used) in f.maps.iter().enumerate() {
        if used {
            texture(&mut src, i, lights.is_some());
        }
    }
    src.push_str(include_str!("material.wgsl"));
    if f.lit {
        src.push_str(&lighting(lights));
    }
    src.push_str(
        r#"
@fragment
fn main(pixel: RasterData) -> @location(0) vec4f {
    let a_position = pixel.local_pos;
    let a_world = pixel.world_pos;
    let a_color = pixel.tint;
    let a_uv = pixel.tex_coord;
    let a_eye = cfg.eye_time.xyz;
    let a_time = cfg.eye_time.w;
    let a_depth = pixel.clip.z;
    let a_varying = pixel.custom_data;
    let a_view = select(unit3(a_eye - a_world), cfg.camera.xyz, cfg.camera.w > 0.5);
    let n_geom = unit3(pixel.world_n);
"#,
    );
    let sample = |i: usize| {
        if f.maps[i] {
            format!("fetch{i}(a_uv)")
        } else {
            "vec4f(1.0)".into()
        }
    };
    let albedo = sample(0);
    writeln!(
        src,
        r#"    let texel = {albedo};
    let opacity = select(cfg.albedo.a * texel.a * a_color.a, 1.0, cfg.surface.z < 0.0);
    if (opacity < cfg.surface.z) {{ discard; }}
    let a_alpha = select(opacity, 1.0, cfg.surface.z > 0.0);
    let linear_color = decode_rgb(cfg.albedo.rgb)*decode_rgb(texel.rgb)*a_color.rgb;
    let a_base = encode_rgb(linear_color);"#
    )
    .unwrap();
    if f.maps[2] {
        src.push_str(
            r#"    let t = unit3(pixel.tangent.xyz - n_geom*dot(n_geom,pixel.tangent.xyz));
    let b = cross(n_geom,t) * pixel.tangent.w;
    let tn = (fetch2(a_uv).xyz*2.0 - vec3f(1.0)) * vec3f(cfg.extra.x, cfg.extra.x, 1.0);
    let a_normal = unit3(t*tn.x + b*tn.y + n_geom*tn.z);
"#,
        );
    } else {
        src.push_str("    let a_normal = n_geom;\n");
    }
    if f.lit {
        let mr = sample(1);
        let emissive = sample(3);
        let occ = sample(4);
        writeln!(
            src,
            r#"    let mr = {mr};
    let ao = mix(1.0, {occ}.r, cfg.extra.y);
    let emission = cfg.glow.rgb * decode_rgb({emissive}.rgb);
    let a_shaded = illuminate(a_world, a_normal, a_view, linear_color,
        cfg.surface.x*mr.b, cfg.surface.y*mr.g, ao, emission);"#
        )
        .unwrap();
    } else {
        src.push_str("    let a_shaded = a_base;\n");
    }
    let roots = emit(&mut src, g, p);
    if let Some(discard) = &roots[1] {
        writeln!(src, "    if ({discard} != 0.0) {{ discard; }}").unwrap();
    }
    let out = roots[0].as_deref().unwrap_or("a_shaded");
    let result = match p.roots[0].map(|i| g.len(i)) {
        Some(4) => out.to_owned(),
        Some(1) => format!("vec4f(vec3f({out}), a_alpha)"),
        _ => format!("vec4f({out}, a_alpha)"),
    };
    writeln!(
        src,
        "    return clamp({result}, vec4f(0.0), vec4f(1.0));\n}}"
    )
    .unwrap();
    src
}
