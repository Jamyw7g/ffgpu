//! Fused fragment lowering and standalone vertex/fragment packages.
use super::{NAMES, Picture};
use crate::{
    Target,
    backend::{export_graphics, translate_shader},
    ir::*,
    package::Destination,
    shader::{wgsl_binary, wgsl_unary},
};
use anyhow::Result;
use naga::ShaderStage;
use serde_json::{Value, json};
use std::{fmt::Write, path::Path};

pub(super) const VERTEX: &str = include_str!("fullscreen.wgsl");

impl Picture {
    pub fn vertex_wgsl(&self) -> &'static str {
        VERTEX
    }

    pub fn fragment_wgsl(&self) -> String {
        self.fragment(None)
    }

    /// Runtime dimensions allow direct integer loads and eliminate the generic size branch.
    pub(crate) fn fragment(&self, sizes: Option<&[(u32, u32)]>) -> String {
        let g = &self.graph;
        let [w, h] = self.size;
        let mut src = String::new();
        let mut direct = [false; 2];
        for (index, &slot) in self.slots.iter().enumerate() {
            let dim = if let Some(inputs) = sizes {
                let (iw, ih) = inputs[index];
                direct[slot as usize] = (iw, ih) == (w, h);
                let needs_linear = !direct[slot as usize]
                    || g.nodes.iter().enumerate().any(|(i, n)| {
                        g.live[i] && matches!(n.op, Op::Pixel(Pixel::Sample{slot:s,..}) if s==slot)
                    });
                if !needs_linear {
                    writeln!(
                        src,
                        "@group(0) @binding({slot}) var tex{slot}: texture_2d<f32>;"
                    )
                    .unwrap();
                    continue;
                }
                format!("vec2i({iw}, {ih})")
            } else {
                format!("vec2i(textureDimensions(tex{slot}, 0))")
            };
            src.push_str(
                &include_str!("sampling.wgsl")
                    .replace("$SIZE", &dim)
                    .replace("$S", &slot.to_string()),
            );
            if sizes.is_none() {
                src.push_str(
                    &include_str!("fetch.wgsl")
                        .replace("$S", &slot.to_string())
                        .replace("$W", &w.to_string())
                        .replace("$H", &h.to_string()),
                );
            }
        }
        if g.nodes
            .iter()
            .enumerate()
            .any(|(i, n)| g.live[i] && matches!(n.op, Op::Pixel(Pixel::Noise(..))))
        {
            src.push_str(include_str!("noise.wgsl"));
        }
        if self.grid == 1 {
            src.push_str(
                "@fragment\nfn main(@builtin(position) pos: vec4f) -> @location(0) vec4f {\n",
            );
        } else {
            src.push_str("fn shade_pixel(pos: vec2f) -> vec4f {\n");
        }
        for (id, &live) in g.live.iter().enumerate() {
            if !live {
                continue;
            }
            let vector = g.size(id) == 4;
            let ty = if vector { "vec4<f32>" } else { "f32" };
            let get = |i: Id| {
                if vector && g.size(i) == 1 {
                    format!("vec4f(v{i})")
                } else {
                    format!("v{i}")
                }
            };
            let expr = match *g.op(id) {
                Op::Input(ref axis) => format!("pos.{axis}"),
                Op::Const(bits) => format!("f32({:?})", f32::from_bits(bits)),
                Op::Unary(op, a) => wgsl_unary(op, &get(a), ty),
                Op::Binary(op, a, b) => wgsl_binary(op, &get(a), &get(b), ty),
                Op::Where(condition, a, b) => format!(
                    "select({}, {}, {} != {ty}(0.0))",
                    get(b),
                    get(a),
                    get(condition)
                ),
                Op::Pixel(Pixel::Color([r, g, b, a])) => format!("vec4f(v{r}, v{g}, v{b}, v{a})"),
                Op::Pixel(Pixel::Channel(c, i)) => format!("v{c}[{i}u]"),
                Op::Pixel(Pixel::Texel { slot, x, y }) => {
                    let p = format!("vec2f(v{x}, v{y})");
                    if direct[slot as usize] {
                        format!("textureLoad(tex{slot}, vec2i({p}), 0)")
                    } else if sizes.is_some() {
                        format!("linear{slot}({p} / vec2f({w}.0, {h}.0))")
                    } else {
                        format!("fetch{slot}({p})")
                    }
                }
                Op::Pixel(Pixel::Sample { slot, u, v }) => {
                    format!("linear{slot}(vec2f(v{u}, v{v}))")
                }
                Op::Pixel(Pixel::Noise(a, b)) => format!("noise2(v{a}, v{b})"),
                _ => unreachable!("non-pixel operation"),
            };
            writeln!(src, "    let v{id}: {ty} = {expr};").unwrap();
        }
        let id = g.output;
        if g.size(id) == 1 {
            writeln!(src, "    return vec4f(vec3f(v{id}), 1.0);").unwrap();
        } else {
            writeln!(src, "    return v{id};").unwrap();
        }
        src.push_str("}\n");
        if self.grid > 1 {
            src.push_str(
                &include_str!("supersample.wgsl").replace("$GRID", &self.grid.to_string()),
            );
        }
        src
    }

    /// Validate both stages on all five targets, without creating a device.
    pub fn check(&self) -> Result<()> {
        translate_shader(VERTEX, ShaderStage::Vertex, &Target::ALL)?;
        translate_shader(&self.fragment_wgsl(), ShaderStage::Fragment, &Target::ALL)?;
        Ok(())
    }

    pub fn export(&self, dir: &Path, targets: &[Target], dxc: Option<&Path>) -> Result<Value> {
        let config = crate::Export {
            dxc,
            ..crate::Export::new(targets)
        };
        config.validate()?;
        self.generate(&mut Destination::Directory(dir), &config)
    }
    pub(crate) fn generate(
        &self,
        dir: &mut Destination<'_>,
        config: &crate::Export<'_>,
    ) -> Result<Value> {
        anyhow::ensure!(
            !config.variants,
            "Picture packages use one portable fragment shader"
        );
        let stages = export_graphics(dir, "picture", VERTEX, &self.fragment_wgsl(), None, config)?;
        let [width, height] = self.size;
        let inputs:Vec<_>=self.slots.iter().map(|&slot| json!({
            "name":NAMES[slot as usize],"group":0,"binding":slot,"format":"rgba8unorm","type":"texture_2d"
        })).collect();
        let manifest = json!({
            "inputs":inputs,"stages":stages,
            "samples_per_pixel":self.samples_per_pixel(),
            "output":{"width":width,"height":height,"format":"rgba8unorm","alpha":"straight","origin":"top-left"},
            "draw":{"topology":"triangle-list","vertex_count":3,"first_vertex":0,"instance_count":1,
                "vertex_buffers":[],"blend":false,"cull_mode":"none","depth":false,"samples":1},
            "optimizations":self.optimizations()
        });
        dir.finish(manifest, crate::Kind::Render, config)
    }
}
