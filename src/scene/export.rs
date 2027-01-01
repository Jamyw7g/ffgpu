//! Packages are self-contained, including the preprocessed geometry and texture payloads.
use super::*;
use crate::{Target, backend::export_graphics, package::Destination};
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write};

impl Scene {
    pub fn export(&self, dir: &Path, targets: &[Target], dxc: Option<&Path>) -> Result<Value> {
        self.export_with_variants(dir, targets, dxc, false)
    }
    pub fn export_with_variants(
        &self,
        dir: &Path,
        targets: &[Target],
        dxc: Option<&Path>,
        variants: bool,
    ) -> Result<Value> {
        let config = crate::Export {
            variants,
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
        ensure!(
            cfg!(target_endian = "little"),
            "Binary mesh export requires a little-endian host"
        );
        let shaders = self.shaders();
        let generic = config.variants.then(|| self.shaders_for(false));
        let mut programs = vec![];
        for (i, pair) in shaders.pairs.iter().enumerate() {
            let stages = export_graphics(
                dir,
                &format!("program{i}"),
                &pair.vertex,
                &pair.fragment,
                None,
                config,
            )?;
            let mut item = json!({"stages":stages});
            if let Some(base) = &generic
                && base.pairs[i] != *pair
            {
                let p = &base.pairs[i];
                let stages = export_graphics(
                    dir,
                    &format!("program{i}.generic"),
                    &p.vertex,
                    &p.fragment,
                    None,
                    config,
                )?;
                item["generic"] = json!({"stages":stages});
            }
            programs.push(item);
        }
        let mut mesh_ids = HashMap::new();
        let mut image_ids = HashMap::new();
        let mut meshes = vec![];
        let mut textures = vec![];
        let mut draws = vec![];
        for (i, (draw, &program)) in self.draws.iter().zip(&shaders.ids).enumerate() {
            let part = &draw.part;
            let m = &part.material;
            let key = Arc::as_ptr(&part.mesh);
            let mesh = if let Some(&id) = mesh_ids.get(&key) {
                id
            } else {
                let id = meshes.len();
                let vertices = format!("mesh{id}.vertices");
                let indices = format!("mesh{id}.indices");
                dir.write(&vertices, bytemuck::cast_slice(&part.mesh.vertices))?;
                dir.write(&indices, bytemuck::cast_slice(&part.mesh.indices))?;
                meshes.push(json!({"vertices":vertices,"indices":indices,"index_count":part.mesh.indices.len(),
                    "vertex_count":part.mesh.vertices.len(),"center":part.mesh.center.to_array()}));
                mesh_ids.insert(key, id);
                id
            };
            let mut maps = vec![];
            for (slot, used) in shaders.pairs[program].maps.iter().enumerate() {
                if !used {
                    continue;
                }
                let image = m.maps[slot].as_ref().unwrap();
                let key = Arc::as_ptr(image);
                let texture = if let Some(&id) = image_ids.get(&key) {
                    id
                } else {
                    let id = textures.len();
                    let file = format!("texture{id}.rgba");
                    dir.write(&file, image.as_raw())?;
                    textures.push(json!({"file":file,"width":image.width(),"height":image.height(),"format":"rgba8unorm"}));
                    image_ids.insert(key, id);
                    id
                };
                let semantic = [
                    "base_color",
                    "metallic_roughness",
                    "normal",
                    "emission",
                    "occlusion",
                ][slot];
                maps.push(json!({"binding":slot+1,"texture":texture,"semantic":semantic}));
            }
            let uniform = format!("draw{i}.uniform");
            dir.write(&uniform, bytemuck::cast_slice(&self.uniforms(draw)))?;
            draws.push(json!({
                "program":program,"mesh":mesh,"uniform":uniform,"textures":maps,
                "depth_write":self.depth && draw.write_depth,"blend":m.blend,
                "world_center":part.transform.transform_point3(part.mesh.center).to_array()
            }));
        }
        let [width, height] = self.size;
        let c = self.camera;
        let resolve = if self.grid > 1 {
            let stages = export_graphics(
                dir,
                "resolve",
                shader::FULLSCREEN,
                &shader::resolve_shader(self.grid, false),
                Some(&shader::resolve_shader(self.grid, true)),
                config,
            )?;
            let [rw, rh] = self.raster_size();
            Some(json!({"width":rw, "height":rh, "grid":self.grid,
                "color_binding":0, "depth_binding":1, "stages":stages}))
        } else {
            None
        };
        let manifest = json!({
            "schedule":"specialized",
            "samples_per_pixel":self.samples_per_pixel(),"resolve":resolve,
            "output":{"width":width,"height":height,"format":"rgba8unorm","origin":"top-left","clear":self.clear.to_array()},
            "camera":{"eye":c.eye.to_array(),"target":c.target.to_array(),"up":c.up.to_array(),"fov":c.fov,
                "near":c.near,"far":c.far,"ortho":c.ortho},"time":self.time,"animated":self.uses_time(),
            "depth":{"format":"depth32float","clear":1.0,"compare":if self.depth{"less"}else{"always"}},
            "geometry":{"topology":"triangle-list","cull_mode":"none","samples":1,
                "index_format":"uint32","byte_order":"little","stride":size_of::<mesh::Vertex>(),"metal_buffer":1,
                "attributes":[
                    {"shaderLocation":0,"offset":0,"format":"float32x3","semantic":"position"},
                    {"shaderLocation":1,"offset":12,"format":"float32x3","semantic":"normal"},
                    {"shaderLocation":2,"offset":24,"format":"float32x2","semantic":"uv"},
                    {"shaderLocation":3,"offset":32,"format":"float32x4","semantic":"color"},
                    {"shaderLocation":4,"offset":48,"format":"float32x4","semantic":"tangent"}
                ]
            },
            "uniform":{"group":0,"binding":0,"bytes":size_of::<Uniforms>(),"matrix_order":"column-major",
                "offsets":{"model":0,"normal_matrix":64,"view_projection":128,"eye":192,"time":204,"albedo":208,
                    "surface":224,"emission":240,"ambient_count":256,"lights":272,"radiance":400,"camera":528,"extra":544}},
            "blend":{"color":{"srcFactor":"src-alpha","dstFactor":"one-minus-src-alpha","operation":"add"},
                "alpha":{"srcFactor":"one","dstFactor":"one-minus-src-alpha","operation":"add"}},
            "programs":programs,"draws":draws,"meshes":meshes,"textures":textures,"stats":self.describe(&shaders)
        });
        if config.dxc.is_some() {
            // A compact, redundant index lets the C++17 example load DXIL without a JSON library.
            for (generic, name) in [(false, "scene.dx12"), (true, "generic.dx12")] {
                dir.write(name, dx12_index(&manifest, generic)?)?;
            }
        }
        dir.finish(manifest, crate::Kind::Scene, config)
    }
}

// Only called on our own freshly constructed manifest. Keep this in sync with
// examples/native/d3d12.hpp and tests/scene_dx12.mjs.
fn dx12_index(manifest: &Value, generic: bool) -> Result<String> {
    let image = &manifest["output"];
    let clear = &image["clear"];
    let textures = manifest["textures"].as_array().unwrap();
    let draws = manifest["draws"].as_array().unwrap();
    let mut lines = String::new();
    writeln!(
        lines,
        "{} {} {} {} {} {} {} {} {}{}",
        image["width"],
        image["height"],
        clear[0],
        clear[1],
        clear[2],
        clear[3],
        u8::from(manifest["depth"]["compare"] == "less"),
        textures.len(),
        draws.len(),
        if manifest["samples_per_pixel"] == 1 {
            String::new()
        } else {
            format!(" {}", manifest["samples_per_pixel"])
        }
    )?;
    for t in textures {
        writeln!(
            lines,
            "{} {} {}",
            t["width"],
            t["height"],
            t["file"].as_str().unwrap()
        )?;
    }
    for d in draws {
        let mesh = &manifest["meshes"][d["mesh"].as_u64().unwrap() as usize];
        let pair = &manifest["programs"][d["program"].as_u64().unwrap() as usize];
        let program = if generic {
            pair.get("generic").unwrap_or(pair)
        } else {
            pair
        };
        for stage in program["stages"].as_array().unwrap() {
            let file = stage["shaders"]
                .as_array()
                .unwrap()
                .iter()
                .find(|shader| shader["target"] == "d3d")
                .and_then(|shader| shader["binary"].as_str())
                .context("Missing DXIL binary for D3D12 index")?;
            write!(lines, "{file} ")?;
        }
        write!(
            lines,
            "{} {} {} {} {} {}",
            mesh["vertices"].as_str().unwrap(),
            mesh["indices"].as_str().unwrap(),
            mesh["index_count"],
            d["uniform"].as_str().unwrap(),
            u8::from(d["blend"] == true),
            u8::from(d["depth_write"] == true)
        )?;
        let mut refs = [-1; 5];
        for t in d["textures"].as_array().unwrap() {
            refs[t["binding"].as_u64().unwrap() as usize - 1] = t["texture"].as_i64().unwrap();
        }
        for id in refs {
            write!(lines, " {id}")?;
        }
        lines.push('\n');
    }
    Ok(lines)
}
