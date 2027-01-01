//! One device and one preparation model for tensors, pictures and scenes.
//! No file I/O, shader export or platform-specific handles are required for execution.
use crate::{
    Backend, Data, Gpu, Kind, Options, Program, Report, Session, Shape, Timing, cpu, plan,
    render::{Picture, RenderSession, RgbaImage},
    scene::{Frame, NativeScene},
};
use anyhow::{Context, Result, bail, ensure};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Device {
    #[default]
    Auto,
    Cpu,
    Gpu,
    Metal,
    Vulkan,
    D3d,
    Opengl,
}

impl Device {
    pub fn backend(self) -> Option<Backend> {
        Some(match self {
            Self::Cpu => return None,
            Self::Auto | Self::Gpu => Backend::Auto,
            Self::Metal => Backend::Metal,
            Self::Vulkan => Backend::Vulkan,
            Self::D3d => Backend::D3d,
            Self::Opengl => Backend::Opengl,
        })
    }

    pub fn open(self, allow_fallback: bool) -> Result<Option<Gpu>> {
        match self.backend().map(Gpu::open).transpose() {
            Err(_) if self == Self::Auto && allow_fallback => Ok(None),
            other => other,
        }
    }
}

#[derive(Default)]
pub enum Inputs {
    #[default]
    None,
    Tensors(Data),
    Images(Vec<RgbaImage>),
}

impl Inputs {
    pub fn vector(name: impl Into<String>, values: impl Into<Vec<f32>>) -> Self {
        Self::Tensors([(name.into(), values.into())].into())
    }
}

#[derive(Debug)]
pub enum Output {
    Tensor { shape: Shape, values: Vec<f32> },
    Picture(RgbaImage),
    Scene(Frame),
}

impl Output {
    pub fn color(&self) -> Result<&RgbaImage> {
        match self {
            Output::Picture(image) => Ok(image),
            Output::Scene(frame) => Ok(&frame.color),
            _ => bail!("A tensor has no color attachment"),
        }
    }
    pub fn values(&self) -> Result<&[f32]> {
        match self {
            Output::Tensor { values, .. } => Ok(values),
            _ => bail!("Expected a tensor result"),
        }
    }
    pub fn save_png(&self, path: impl AsRef<Path>) -> Result<()> {
        crate::render::save_png(self.color()?, path.as_ref())
    }
}

/// Reuse a single device and queue across different programs. Auto may fall
/// back if device creation fails. Explicit GPU choices always report failures.
pub struct Runtime {
    gpu: Option<Gpu>,
    label: String,
    #[cfg(target_os = "macos")]
    cgl_limit: Option<u32>,
}

impl Runtime {
    pub fn new() -> Result<Self> {
        Self::open(Device::Auto)
    }

    pub fn open(device: Device) -> Result<Self> {
        #[cfg(target_os = "macos")]
        if device == Device::Opengl {
            let (label, limit) = NativeScene::gl_device()?;
            return Ok(Self {
                gpu: None,
                label,
                cgl_limit: Some(limit),
            });
        }
        let gpu = device.open(true)?;
        let label = gpu
            .as_ref()
            .map_or_else(|| "CPU".into(), |g| format!("{} / {}", g.backend, g.name));
        Ok(Self {
            gpu,
            label,
            #[cfg(target_os = "macos")]
            cgl_limit: None,
        })
    }

    pub fn device(&self) -> &str {
        &self.label
    }
    /// Upper bound per render target axis. Available memory and the number
    /// of scene samples can further restrict the requested output size.
    pub fn max_render_dimension(&self) -> u32 {
        let cap = crate::render::MAX_DIMENSION;
        #[cfg(target_os = "macos")]
        if let Some(limit) = self.cgl_limit {
            return cap.min(limit);
        }
        self.gpu.as_ref().map_or(cap, |gpu| {
            cap.min(gpu.device().limits().max_texture_dimension_2d)
        })
    }
    pub fn is_cpu(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.cgl_limit.is_some() {
            return false;
        }
        self.gpu.is_none()
    }
    pub fn backend(&self) -> &str {
        if let Some(gpu) = &self.gpu {
            &gpu.backend
        } else if self.is_cpu() {
            "CPU"
        } else {
            "OpenGL"
        }
    }
    pub fn timer(&self) -> &'static str {
        self.gpu.as_ref().map_or("wall_sync", Gpu::timer)
    }
    pub fn gpu(&self) -> Option<&Gpu> {
        self.gpu.as_ref()
    }

    pub fn run(&self, program: &Program, inputs: Inputs) -> Result<Output> {
        self.prepare(program, inputs)?.run()
    }
    pub fn eval(&self, source: &str, inputs: Inputs) -> Result<Output> {
        self.prepare_source(source, inputs)?.run()
    }
    pub fn prepare_source(&self, source: &str, inputs: Inputs) -> Result<Executable> {
        self.prepare_at(source, Path::new("."), inputs)
    }
    pub fn load(&self, path: impl AsRef<Path>, inputs: Inputs) -> Result<Executable> {
        let path = path.as_ref();
        let source = crate::Compiler::default().read_source(path)?;
        self.prepare_at(&source, path.parent().unwrap_or(Path::new(".")), inputs)
            .with_context(|| format!("Preparing {}", path.display()))
    }
    fn prepare_at(&self, source: &str, root: &Path, inputs: Inputs) -> Result<Executable> {
        let mut compiler = crate::Compiler::default();
        match &inputs {
            Inputs::Images(images) => {
                compiler.size = images.first().map(|i| [i.width(), i.height()]);
            }
            Inputs::Tensors(data) => {
                compiler.infer_vectors(source, data.iter().map(|(k, v)| (k.as_str(), v.len())))?
            }
            Inputs::None => {}
        }
        let program = compiler.compile_at(source, root)?;
        self.prepare(&program, inputs)
    }
    pub fn prepare(&self, program: &Program, inputs: Inputs) -> Result<Executable> {
        self.prepare_with_options(program, inputs, &Options::default())
    }
    pub fn prepare_with_options(
        &self,
        program: &Program,
        inputs: Inputs,
        options: &Options,
    ) -> Result<Executable> {
        let gpu = self.gpu.as_ref();
        #[cfg(target_os = "macos")]
        if self.cgl_limit.is_some() && program.kind() == Kind::Compute {
            bail!(
                "macOS OpenGL 4.1 does not support compute shaders. Use auto or export GLSL for an OpenGL 4.3 host"
            );
        }
        ensure!(
            !options.verify || !self.is_cpu(),
            "Verification requires a GPU"
        );
        let engine = match program {
            Program::Compute(g) => {
                let data = match inputs {
                    Inputs::None => Data::new(),
                    Inputs::Tensors(d) => d,
                    _ => bail!("Expected tensor inputs"),
                };
                g.validate_data(&data)?;
                ensure!(data.len() == g.inputs().len(), "Unused tensor input");
                if let Some(gpu) = gpu {
                    Engine::Compute(Box::new(gpu.prepare(&plan(g)?, &data, options)?))
                } else {
                    Engine::CpuCompute(data)
                }
            }
            Program::Render(p) => {
                let images = match inputs {
                    Inputs::None => Vec::new(),
                    Inputs::Images(v) => v,
                    _ => bail!("Expected image inputs"),
                };
                p.check_inputs(&images)?;
                if let Some(gpu) = gpu {
                    Engine::Render(Box::new(
                        gpu.prepare_render_with_options(p, &images, options)?,
                    ))
                } else {
                    #[cfg(target_os = "macos")]
                    if self.cgl_limit.is_some() {
                        Engine::GlRender(Box::new(crate::scene::gl::GlPicture::new(
                            p, &images, options,
                        )?))
                    } else {
                        Engine::CpuRender(images)
                    }
                    #[cfg(not(target_os = "macos"))]
                    Engine::CpuRender(images)
                }
            }
            Program::Scene(s) => {
                ensure!(
                    matches!(inputs, Inputs::None),
                    "Scenes load assets from the source directory"
                );
                if let Some(gpu) = gpu {
                    Engine::Scene(Box::new(NativeScene::on_device(s, gpu, options)?))
                } else {
                    #[cfg(target_os = "macos")]
                    if self.cgl_limit.is_some() {
                        Engine::Scene(Box::new(NativeScene::new_with_options(
                            s,
                            Backend::Opengl,
                            options,
                        )?))
                    } else {
                        Engine::CpuScene
                    }
                    #[cfg(not(target_os = "macos"))]
                    Engine::CpuScene
                }
            }
        };
        Ok(Executable {
            program: program.clone(),
            engine,
            filters: Vec::new(),
        })
    }
}

enum Engine {
    CpuCompute(Data),
    CpuRender(Vec<RgbaImage>),
    CpuScene,
    Compute(Box<Session>),
    Render(Box<RenderSession>),
    #[cfg(target_os = "macos")]
    GlRender(Box<crate::scene::gl::GlPicture>),
    Scene(Box<NativeScene>),
}

/// A prepared program owns its resources. Repeated updates and calls preserve
/// the pipelines, schedules, buffers and render targets.
pub struct Executable {
    program: Program,
    engine: Engine,
    filters: Vec<Filter>,
}
struct Filter {
    picture: Arc<Picture>,
    gpu: Option<RenderSession>,
}
impl Executable {
    pub fn program(&self) -> &Program {
        &self.program
    }
    pub fn kind(&self) -> Kind {
        if self.filters.is_empty() {
            self.program.kind()
        } else {
            Kind::Render
        }
    }

    pub fn reports(&self) -> &[Report] {
        match &self.engine {
            Engine::Compute(s) => s.reports(),
            #[cfg(target_os = "macos")]
            Engine::GlRender(s) => std::slice::from_ref(&s.report),
            Engine::Render(s) => std::slice::from_ref(s.report()),
            Engine::Scene(s) => std::slice::from_ref(&s.report),
            _ => &[],
        }
    }
    pub fn write(&mut self, name: &str, values: &[f32]) -> Result<()> {
        match &mut self.engine {
            Engine::Compute(s) => s.write(name, values),
            Engine::CpuCompute(data) => {
                let slot = data.get_mut(name).context("Unknown tensor input")?;
                ensure!(
                    slot.len() == values.len() && values.iter().all(|v| v.is_finite()),
                    "Invalid tensor input"
                );
                slot.copy_from_slice(values);
                Ok(())
            }
            _ => bail!("Only compute programs accept tensor updates"),
        }
    }
    pub fn upload(&mut self, images: Vec<RgbaImage>) -> Result<()> {
        match &mut self.engine {
            #[cfg(target_os = "macos")]
            Engine::GlRender(s) => s.upload(&images),
            Engine::Render(s) => s.upload(&images),
            Engine::CpuRender(old) => {
                ensure!(
                    old.iter()
                        .map(RgbaImage::dimensions)
                        .eq(images.iter().map(RgbaImage::dimensions)),
                    "Image count or dimensions changed"
                );
                *old = images;
                Ok(())
            }
            _ => bail!("Only image programs accept image uploads"),
        }
    }
    pub fn set_time(&mut self, time: f32) -> Result<()> {
        let Program::Scene(s) = &mut self.program else {
            bail!("Only scenes accept time")
        };
        if let Engine::Scene(session) = &mut self.engine {
            session.set_time(time)?;
        }
        Arc::make_mut(s).set_time(time)
    }
    pub fn set_camera(&mut self, eye: [f32; 3], target: [f32; 3]) -> Result<()> {
        let Program::Scene(s) = &mut self.program else {
            bail!("Only scenes have cameras")
        };
        if let Engine::Scene(session) = &mut self.engine {
            session.set_camera(eye, target)?;
        }
        Arc::make_mut(s).set_camera(eye, target)
    }
    /// Append a one-input image expression at the current output size.
    /// Only the final color is returned. The source keeps its own input and
    /// camera controls. No intermediate pixels cross the CPU/GPU boundary.
    pub fn filter(&mut self, source: &str) -> Result<&mut Self> {
        let size = match self.filters.last() {
            Some(stage) => stage.picture.size(),
            None => match &self.program {
                Program::Render(p) => p.size(),
                Program::Scene(s) => s.size(),
                Program::Compute(_) => bail!("A filter requires a picture or scene"),
            },
        };
        self.then(&Program::Render(Arc::new(Picture::compile(
            source, size[0], size[1],
        )?)))
    }

    /// Append a compiled image program, optionally changing output dimensions.
    /// If preparation fails, the previously prepared sequence is unchanged.
    pub fn then(&mut self, program: &Program) -> Result<&mut Self> {
        let Program::Render(picture) = program else {
            bail!("Post-processing requires a picture program");
        };
        ensure!(
            picture.slots.len() == 1,
            "A filter must read exactly one image"
        );
        let previous = self.filters.last().and_then(|f| f.gpu.as_ref());
        let resident = if let Some(prev) = previous {
            Some((prev.gpu(), prev.color()))
        } else {
            match &mut self.engine {
                Engine::Render(p) => Some((p.gpu(), p.color())),
                Engine::Scene(s) => {
                    #[cfg(target_os = "macos")]
                    if let Some(gl) = s.gl() {
                        gl.append(picture)?;
                    }
                    s.resident().map(|s| (s.gpu(), s.color()))
                }
                #[cfg(target_os = "macos")]
                Engine::GlRender(p) => {
                    p.append(picture)?;
                    None
                }
                Engine::CpuScene | Engine::CpuRender(_) => None,
                _ => bail!("A filter requires a picture or scene"),
            }
        };
        let gpu = resident
            .map(|(gpu, tex)| gpu.prepare_render_textures(picture, &[tex]))
            .transpose()?;
        self.filters.push(Filter {
            picture: Arc::clone(picture),
            gpu,
        });
        Ok(self)
    }

    pub fn picture_verification(&self) -> Option<u8> {
        match &self.engine {
            Engine::Render(s) => s.verified_error(),
            #[cfg(target_os = "macos")]
            Engine::GlRender(p) => p.verified_error,
            _ => None,
        }
    }
    pub fn scene_verification(&self) -> Option<&crate::scene::PixelDiff> {
        match &self.engine {
            Engine::Scene(s) => s.verification.as_ref(),
            _ => None,
        }
    }
    fn encode_filters(&self, encoder: &mut wgpu::CommandEncoder, query: Option<&wgpu::QuerySet>) {
        match &self.engine {
            Engine::Render(p) => p.encode_stage(encoder, query, true, false),
            Engine::Scene(s) => s.resident().unwrap().encode_stage(encoder, query, false),
            _ => unreachable!(),
        }
        for (i, stage) in self.filters.iter().enumerate() {
            let last = i + 1 == self.filters.len();
            stage
                .gpu
                .as_ref()
                .unwrap()
                .encode_stage(encoder, query.filter(|_| last), false, last);
        }
    }
    /// Time all prepared GPU passes without a host transfer.
    pub fn benchmark(&mut self, samples: usize) -> Result<Timing> {
        if let Some(last) = self.filters.last().and_then(|f| f.gpu.as_ref()) {
            ensure!(
                (3..=101).contains(&samples),
                "Drawing requires 3 to 101 timing samples"
            );
            let timer = crate::gpu::Timer::new(last.gpu());
            let measure =
                || timer.measure("filters", 1, |encoder, q| self.encode_filters(encoder, q));
            for _ in 0..3 {
                measure()?;
            }
            let times = (0..samples).map(|_| measure()).collect::<Result<_>>()?;
            return Timing::summarize(times, 1);
        }
        match &mut self.engine {
            Engine::Compute(s) => s.benchmark(samples),
            Engine::Render(s) => s.benchmark(samples),
            Engine::Scene(s) => s.benchmark(samples),
            #[cfg(target_os = "macos")]
            Engine::GlRender(p) => p.benchmark(samples),
            _ => bail!("Benchmarking requires a GPU"),
        }
    }
    pub fn run(&mut self) -> Result<Output> {
        if let Some(last) = self.filters.last().and_then(|stage| stage.gpu.as_ref()) {
            let gpu = last.gpu();
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            self.encode_filters(&mut encoder, None);
            gpu.queue().submit([encoder.finish()]);
            return Ok(Output::Picture(last.read()?));
        }
        let mut output = match (&self.program, &mut self.engine) {
            (Program::Compute(g), engine) => {
                let values = match engine {
                    Engine::Compute(s) => s.run()?,
                    Engine::CpuCompute(data) => cpu(g, data)?,
                    _ => unreachable!(),
                };
                Output::Tensor {
                    shape: g.output_shape().clone(),
                    values,
                }
            }
            (Program::Render(p), Engine::CpuRender(images)) => {
                Output::Picture(p.render_cpu(images)?)
            }
            (Program::Render(_), Engine::Render(s)) => Output::Picture(s.run()?),
            #[cfg(target_os = "macos")]
            (Program::Render(_), Engine::GlRender(s)) => return Ok(Output::Picture(s.run()?)),
            (Program::Scene(s), Engine::CpuScene) => Output::Scene(s.render_cpu()),
            (Program::Scene(_), Engine::Scene(s)) => {
                #[cfg(target_os = "macos")]
                if !self.filters.is_empty()
                    && let Some(gl) = s.gl()
                {
                    return Ok(Output::Picture(gl.run_color()?));
                }
                Output::Scene(s.run()?)
            }
            _ => unreachable!(),
        };
        for stage in &self.filters {
            output = Output::Picture(
                stage
                    .picture
                    .render_cpu(std::slice::from_ref(output.color()?))?,
            );
        }
        Ok(output)
    }
}
