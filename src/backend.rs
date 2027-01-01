//! Validate once, then emit real target shaders and explicit host-side binding metadata.
use crate::{ir::*, package::Destination, plan::*, shader::*};
use anyhow::{Context, Result, anyhow, ensure};
use naga::{
    ShaderStage,
    back::{glsl, hlsl, msl, spv},
    valid::{Capabilities, ValidationFlags, Validator},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[value(name = "opengl", alias = "gl")]
    OpenGL,
    Vulkan,
    #[value(name = "d3d", alias = "dx12")]
    D3D,
    Metal,
    #[value(name = "webgpu", alias = "wgsl")]
    WebGPU,
}

impl Target {
    pub const ALL: [Self; 5] = [
        Self::OpenGL,
        Self::Vulkan,
        Self::D3D,
        Self::Metal,
        Self::WebGPU,
    ];
    pub fn extension(self) -> &'static str {
        match self {
            Self::OpenGL => "comp",
            Self::Vulkan => "spv",
            Self::D3D => "hlsl",
            Self::Metal => "metal",
            Self::WebGPU => "wgsl",
        }
    }
}

pub struct Artifact {
    pub target: Target,
    pub entry: String,
    pub bytes: Vec<u8>,
    /// GLSL 4.10 textures are assigned to units via glUniform1i.
    pub gl_samplers: BTreeMap<u32, String>,
}

pub fn translate(k: &Kernel, targets: &[Target]) -> Result<Vec<Artifact>> {
    translate_shader(&k.wgsl, ShaderStage::Compute, targets)
}

pub(crate) fn translate_shader(
    src: &str,
    stage: ShaderStage,
    targets: &[Target],
) -> Result<Vec<Artifact>> {
    let module =
        naga::front::wgsl::parse_str(src).map_err(|e| anyhow!("{}", e.emit_to_string(src)))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| anyhow!("{}", e.emit_to_string(src)))?;
    let bindings: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, v)| v.binding)
        .collect();
    let resources: BTreeMap<_, _> = module
        .global_variables
        .iter()
        .filter_map(|(_, v)| v.binding.map(|binding| (binding.binding, v.space)))
        .collect();
    let mut artifacts = vec![];
    for &target in targets {
        let mut entry = "main".to_owned();
        let mut gl_samplers = BTreeMap::new();
        let bytes = match target {
            Target::WebGPU => src.as_bytes().to_vec(),
            Target::OpenGL => {
                let opt = glsl::Options {
                    version: glsl::Version::Desktop(if stage == ShaderStage::Compute {
                        430
                    } else {
                        410
                    }),
                    binding_map: bindings.iter().map(|b| (*b, b.binding as u8)).collect(),
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                };
                let pipe = glsl::PipelineOptions {
                    shader_stage: stage,
                    entry_point: entry.clone(),
                    multiview: None,
                };
                let mut out = String::new();
                let reflection =
                    glsl::Writer::new(&mut out, &module, &info, &opt, &pipe, Default::default())?
                        .write()?;
                for (name, mapping) in reflection.texture_mapping {
                    let binding = module.global_variables[mapping.texture]
                        .binding
                        .context("Missing texture binding")?;
                    gl_samplers.insert(binding.binding, name);
                }
                out.into_bytes()
            }
            Target::Vulkan => {
                let opt = spv::Options {
                    lang_version: (1, 0),
                    fake_missing_bindings: false,
                    binding_map: bindings
                        .iter()
                        .map(|b| {
                            (
                                *b,
                                spv::BindingInfo {
                                    descriptor_set: 0,
                                    binding: b.binding,
                                    ..Default::default()
                                },
                            )
                        })
                        .collect(),
                    zero_initialize_workgroup_memory: spv::ZeroInitializeWorkgroupMemoryMode::None,
                    ..Default::default()
                };
                workgroup_layout(spv::write_vec(&module, &info, &opt, None)?)?
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
                    .collect()
            }
            Target::D3D => {
                let opt = hlsl::Options {
                    shader_model: hlsl::ShaderModel::V6_0,
                    fake_missing_bindings: false,
                    binding_map: bindings
                        .iter()
                        .map(|b| {
                            (
                                *b,
                                hlsl::BindTarget {
                                    register: b.binding,
                                    ..Default::default()
                                },
                            )
                        })
                        .collect(),
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                };
                let mut out = String::new();
                let refl = hlsl::Writer::new(&mut out, &opt, &Default::default())
                    .write(&module, &info, None)?;
                entry = refl
                    .entry_point_names
                    .into_iter()
                    .next()
                    .context("Missing HLSL entry point")??;
                out.into_bytes()
            }
            Target::Metal => {
                let res = msl::EntryPointResources {
                    resources: bindings
                        .iter()
                        .map(|b| {
                            (
                                *b,
                                msl::BindTarget {
                                    buffer: (resources[&b.binding] != naga::AddressSpace::Handle)
                                        .then_some(b.binding as u8),
                                    texture: (resources[&b.binding] == naga::AddressSpace::Handle)
                                        .then_some(b.binding as u8),
                                    mutable: stage == ShaderStage::Compute
                                        && b.binding as usize == bindings.len() - 1,
                                    ..Default::default()
                                },
                            )
                        })
                        .collect(),
                    ..Default::default()
                };
                let opt = msl::Options {
                    lang_version: (2, 2),
                    per_entry_point_map: [(entry.clone(), res)].into(),
                    fake_missing_bindings: false,
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                };
                let (out, refl) = msl::write_string(&module, &info, &opt, &Default::default())?;
                entry = refl
                    .entry_point_names
                    .into_iter()
                    .next()
                    .context("Missing MSL entry point")??;
                out.into_bytes()
            }
        };
        artifacts.push(Artifact {
            target,
            entry,
            bytes,
            gl_samplers,
        });
    }
    Ok(artifacts)
}

impl Plan<'_> {
    pub fn defaults(&self) -> Vec<Schedule> {
        self.stages
            .iter()
            .map(|s| s.candidates(self.graph)[0])
            .collect()
    }
    pub fn export(&self, dir: &Path, targets: &[Target], schedules: &[Schedule]) -> Result<Value> {
        self.export_package(dir, targets, schedules, false, None)
    }
    pub fn export_variants(&self, dir: &Path, targets: &[Target]) -> Result<Value> {
        self.export_package(dir, targets, &self.defaults(), true, None)
    }
    pub fn export_package(
        &self,
        dir: &Path,
        targets: &[Target],
        schedules: &[Schedule],
        variants: bool,
        dxc: Option<&Path>,
    ) -> Result<Value> {
        crate::Export {
            variants,
            dxc,
            ..crate::Export::new(targets)
        }
        .write_plan(self, schedules, dir)
    }
    pub(crate) fn generate(
        &self,
        dir: &mut Destination<'_>,
        schedules: &[Schedule],
        config: &crate::Export<'_>,
    ) -> Result<Value> {
        let crate::Export {
            targets,
            variants,
            dxc,
            ..
        } = *config;
        ensure!(
            schedules.len() == self.stages.len(),
            "Schedule count does not match the number of stages"
        );
        let g = self.graph;
        let mut stages = vec![];
        let mut files = vec![];
        let mut binaries = vec![];
        for (i, (stage, &schedule)) in self.stages.iter().zip(schedules).enumerate() {
            let mut emit = |choice: Schedule, suffix: &str| -> Result<Value> {
                let kernel = lower(g, stage, choice)?;
                let mut shaders = vec![];
                for artifact in translate(&kernel, targets)
                    .with_context(|| format!("Stage {i}, {}", choice.label()))?
                {
                    let name = format!("kernel_{i:03}{suffix}.{}", artifact.target.extension());
                    let mut shader =
                        json!({"target":artifact.target,"entry":artifact.entry,"file":name});
                    if artifact.target == Target::D3D {
                        // Naga uses vector ternaries, valid with HLSL 2018 semantics.
                        shader["profile"] = json!("cs_6_0");
                        shader["hlsl_version"] = json!("2018");
                    }
                    if artifact.target == Target::D3D
                        && let Some(compiler) = dxc
                    {
                        let binary = format!("kernel_{i:03}{suffix}.dxil");
                        shader["binary"] = json!(binary);
                        binaries.push((compiler, name.clone(), artifact.entry, binary));
                    }
                    shaders.push(shader);
                    files.push((name, artifact.bytes));
                }
                let shared_bytes = match choice {
                    Schedule::Tree { threads } | Schedule::SoftmaxRegisters { threads } => {
                        vec![threads * 4]
                    }
                    Schedule::Gemm {
                        tile,
                        block,
                        shared: true,
                    } => vec![tile * tile * block * 4; 2],
                    _ => vec![],
                };
                Ok(
                    json!({"name":choice.label(),"schedule":choice,"workgroup":kernel.workgroup,
                    "dispatch":kernel.dispatch,"metal_threadgroup_bytes":shared_bytes,"shaders":shaders}),
                )
            };
            let mut entry = emit(schedule, "")?;
            if variants {
                let mut alternatives = Vec::new();
                for c in stage.candidates(g) {
                    if c != schedule {
                        alternatives.push(emit(c, &format!("_{}", c.label()))?);
                    }
                }
                entry["alternatives"] = json!(alternatives);
                entry["baseline"] = json!(stage.baseline(g).label());
            }
            let bindings: Vec<_> = stage
                .inputs
                .iter()
                .chain([&stage.output])
                .enumerate()
                .map(|(binding, &x)| {
                    json!({"binding":binding,"access":if x==stage.output{"read_write"}else{"read"},
                       "slot":self.slots[&x],"shape":g.shape(x),"bytes":g.shape(x).bytes()})
                })
                .collect();
            entry["kind"] = json!(stage.kind);
            entry["bindings"] = json!(bindings);
            stages.push(entry);
        }
        let mut inputs = vec![];
        for (&id, &slot) in &self.slots {
            match g.op(id) {
                Op::Input(name)=>inputs.push(json!({"name":name,"shape":g.shape(id),"slot":slot})),
                Op::Literal(bits)=>inputs.push(json!({"values":bits.iter().copied().map(f32::from_bits).collect::<Vec<_>>(),"shape":g.shape(id),"slot":slot})),
                _=>{}
            }
        }
        let manifest = json!({"dtype":"f32","layout":"row-major","inputs":inputs,
            "output":{"shape":g.output_shape(),"slot":self.slots[&g.output],"bytes":g.output_shape().bytes()},
            "slot_bytes":self.slot_bytes,"stages":stages});
        dir.create()?;
        for (file, bytes) in files {
            dir.write(&file, bytes)?;
        }
        for (compiler, input, entry, output) in binaries {
            compile_dxil(
                compiler,
                dir.directory()?,
                &input,
                &entry,
                "cs_6_0",
                &output,
            )?;
        }
        dir.finish(manifest, crate::Kind::Compute, config)
    }
}

// Naga 30 decorates every OpTypeArray with ArrayStride, even in Workgroup
// storage. Vulkan VUID-StandaloneSpirv-None-10684 forbids that explicit
// layout. The same type may also be a bound storage buffer, where the stride
// is required. Give *only* the Workgroup pointer an undecorated array type.
// Our shaders use flat scratch arrays accessed by element, never whole-array
// copies or initializers. Run tests/export.rs with spirv-val after upgrades.
fn workgroup_layout(words: Vec<u32>) -> Result<Vec<u32>> {
    use spirv::{Op, StorageClass};
    use std::collections::BTreeMap;
    let mut arrays = BTreeMap::new();
    let mut out = words[..5].to_vec();
    let mut slice = &words[5..];
    while !slice.is_empty() {
        let n = (slice[0] >> 16) as usize;
        ensure!(n > 0 && n <= slice.len(), "Invalid SPIR-V instruction");
        let (inst, rest) = slice.split_at(n);
        slice = rest;
        let op = inst[0] & 0xffff;
        if op == Op::TypeArray as u32 {
            arrays.insert(inst[1], inst);
        }
        if op == Op::TypePointer as u32
            && inst[2] == StorageClass::Workgroup as u32
            && let Some(ty) = arrays.get(&inst[3])
        {
            let fresh = out[3];
            out[3] += 1;
            out.extend([ty[0], fresh, ty[2], ty[3]]);
            out.extend([inst[0], inst[1], inst[2], fresh]);
        } else {
            out.extend_from_slice(inst);
        }
    }
    Ok(out)
}

pub(crate) fn compile_dxil(
    compiler: &Path,
    dir: &Path,
    input: &str,
    entry: &str,
    profile: &str,
    output: &str,
) -> Result<()> {
    let path = dir.join(output);
    let result = std::process::Command::new(compiler)
        .args(["-T", profile, "-HV", "2018", "-E", entry, "-O3", "-Fo"])
        .arg(&path)
        .arg(dir.join(input))
        .output()
        .with_context(|| format!("Could not start DXC, {}", compiler.display()))?;
    ensure!(
        result.status.success(),
        "DXC failed to compile {input}, {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    ensure!(
        fs::read(&path)?.starts_with(b"DXBC"),
        "DXC did not produce a valid container"
    );
    Ok(())
}

/// Shared graphics-stage export for both full-screen and indexed passes.
// GLSL uses a non-comparison sampler2D for raw depth fetches. Other targets
// can load directly from a WGSL depth texture. Keep ordinary shader generation shared.
pub(crate) fn translate_graphics_stage(
    source: &str,
    stage: ShaderStage,
    gl_fragment: Option<&str>,
    targets: &[Target],
) -> Result<Vec<Artifact>> {
    if stage == ShaderStage::Fragment
        && let Some(gl) = gl_fragment
    {
        return targets
            .iter()
            .map(|&target| {
                let code = if target == Target::OpenGL { gl } else { source };
                Ok(translate_shader(code, stage, &[target])?.remove(0))
            })
            .collect();
    }
    translate_shader(source, stage, targets)
}

pub(crate) fn export_graphics(
    dir: &mut Destination<'_>,
    prefix: &str,
    vertex: &str,
    fragment: &str,
    gl_fragment: Option<&str>,
    config: &crate::Export<'_>,
) -> Result<Vec<Value>> {
    let crate::Export { targets, dxc, .. } = *config;
    let mut stages = vec![];
    let mut files = vec![];
    let mut binaries = vec![];
    for (source, stage, name, suffix, profile) in [
        (vertex, ShaderStage::Vertex, "vertex", "vert", "vs_6_0"),
        (
            fragment,
            ShaderStage::Fragment,
            "fragment",
            "frag",
            "ps_6_0",
        ),
    ] {
        let mut shaders = vec![];
        for artifact in translate_graphics_stage(source, stage, gl_fragment, targets)
            .with_context(|| format!("Generating the {name} shader"))?
        {
            let target = artifact.target;
            let base = format!("{prefix}.{suffix}");
            let file = if target == Target::OpenGL {
                base.clone()
            } else {
                format!("{base}.{}", target.extension())
            };
            let mut item = json!({"target":target,"file":file,"entry":artifact.entry});
            if target == Target::OpenGL {
                item["samplers"] = json!(artifact.gl_samplers);
            }
            if target == Target::D3D {
                item["profile"] = json!(profile);
                item["hlsl_version"] = json!("2018");
                if let Some(compiler) = dxc {
                    let binary = format!("{base}.dxil");
                    item["binary"] = json!(binary);
                    binaries.push((compiler, file.clone(), artifact.entry, profile, binary));
                }
            }
            shaders.push(item);
            files.push((file, artifact.bytes));
        }
        stages.push(json!({"kind":name,"shaders":shaders}));
    }
    dir.create()?;
    for (name, bytes) in files {
        dir.write(&name, bytes)?;
    }
    for (compiler, input, entry, profile, binary) in binaries {
        compile_dxil(compiler, dir.directory()?, &input, &entry, profile, &binary)?;
    }
    Ok(stages)
}
