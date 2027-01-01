//! One device-selection API for command-line and C clients.
use super::{Frame, PixelDiff, Scene, SceneSession, shader::Shaders};
use crate::{Backend, Gpu, Options, Report, Timing, Trial, Tune, tune::store};
use anyhow::{Result, ensure};
use std::{fs, path::PathBuf};

enum Engine {
    Gpu(Box<SceneSession>),
    #[cfg(target_os = "macos")]
    Gl(Box<super::gl::GlScene>),
}

pub struct NativeScene {
    engine: Engine,
    pub report: Report,
    pub verification: Option<PixelDiff>,
    pub name: String,
    pub backend: String,
    pub timer: &'static str,
}
impl NativeScene {
    #[cfg(target_os = "macos")]
    pub(crate) fn gl_device() -> Result<(String, u32)> {
        super::gl::GlScene::device_info()
    }
    pub fn on_device(scene: &Scene, gpu: &Gpu, options: &Options) -> Result<Self> {
        ensure!(
            (1..=101).contains(&options.samples),
            "Sample count must be between 1 and 101"
        );
        choose(scene, Some(gpu), options)
    }
    pub fn new(scene: &Scene, backend: Backend) -> Result<Self> {
        Self::new_with_options(scene, backend, &Options::default())
    }
    pub fn new_with_options(scene: &Scene, backend: Backend, options: &Options) -> Result<Self> {
        ensure!(
            (1..=101).contains(&options.samples),
            "Sample count must be between 1 and 101"
        );
        let adapter = match backend {
            #[cfg(target_os = "macos")]
            Backend::Opengl => None,
            _ => Some(Gpu::open(backend)?),
        };
        choose(scene, adapter.as_ref(), options)
    }
    fn build(scene: &Scene, adapter: Option<&Gpu>, shaders: &Shaders, label: &str) -> Result<Self> {
        let report = Report {
            kind: "scene",
            source: "static",
            selected: label.to_owned(),
            baseline: GENERIC.to_owned(),
            trials: vec![],
            rejected: vec![],
        };
        #[cfg(target_os = "macos")]
        if adapter.is_none() {
            let session = super::gl::GlScene::new(scene, shaders)?;
            return Ok(Self {
                report,
                verification: None,
                name: session.name.clone(),
                backend: "OpenGL".into(),
                timer: "wall_sync",
                engine: Engine::Gl(Box::new(session)),
            });
        }
        let gpu = adapter.expect("missing native GPU");
        let session = gpu.prepare_scene_shaders(scene, shaders)?;
        Ok(Self {
            engine: Engine::Gpu(Box::new(session)),
            report,
            verification: None,
            timer: gpu.timer(),
            name: gpu.name.clone(),
            backend: gpu.backend.clone(),
        })
    }
    pub(crate) fn resident(&self) -> Option<&SceneSession> {
        match &self.engine {
            Engine::Gpu(s) => Some(s),
            #[cfg(target_os = "macos")]
            Engine::Gl(_) => None,
        }
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn gl(&mut self) -> Option<&mut super::gl::GlScene> {
        match &mut self.engine {
            Engine::Gl(s) => Some(s),
            Engine::Gpu(_) => None,
        }
    }
    pub fn run(&self) -> Result<Frame> {
        match &self.engine {
            Engine::Gpu(s) => s.run(),
            #[cfg(target_os = "macos")]
            Engine::Gl(s) => s.run(),
        }
    }
    fn measure(&self) -> Result<f64> {
        match &self.engine {
            Engine::Gpu(s) => s.measure(),
            #[cfg(target_os = "macos")]
            Engine::Gl(s) => s.measure(),
        }
    }
    pub fn benchmark(&self, samples: usize) -> Result<Timing> {
        match &self.engine {
            Engine::Gpu(s) => s.benchmark(samples),
            #[cfg(target_os = "macos")]
            Engine::Gl(s) => s.benchmark(samples),
        }
    }
    pub fn set_time(&mut self, seconds: f32) -> Result<()> {
        match &mut self.engine {
            Engine::Gpu(s) => s.set_time(seconds),
            #[cfg(target_os = "macos")]
            Engine::Gl(s) => s.set_time(seconds),
        }
    }
    pub fn set_camera(&mut self, eye: [f32; 3], target: [f32; 3]) -> Result<()> {
        match &mut self.engine {
            Engine::Gpu(s) => s.set_camera(eye, target),
            #[cfg(target_os = "macos")]
            Engine::Gl(s) => s.set_camera(eye, target),
        }
    }
}

const GENERIC: &str = "generic";
const SPECIALIZED: &str = "specialized";

fn cache_path(
    scene: &Scene,
    adapter: Option<&Gpu>,
    opt: &Options,
    shaders: &Shaders,
) -> Result<Option<PathBuf>> {
    let Some(dir) = &opt.cache else {
        return Ok(None);
    };
    let mut h = blake3::Hasher::new();
    h.update(b"ffgpu-scene-v1");
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    match adapter {
        Some(gpu) => h.update(gpu.fingerprint.as_bytes()),
        #[cfg(target_os = "macos")]
        None => h.update(super::gl::GlScene::device_info()?.0.as_bytes()),
        #[cfg(not(target_os = "macos"))]
        None => unreachable!(),
    };
    h.update(bytemuck::cast_slice(&scene.size));
    h.update(&scene.grid.to_le_bytes());
    h.update(&[u8::from(scene.depth)]);
    for pair in &shaders.pairs {
        h.update(pair.vertex.as_bytes());
        h.update(pair.fragment.as_bytes());
    }
    for (d, &id) in scene.draws.iter().zip(&shaders.ids) {
        h.update(&id.to_le_bytes());
        h.update(&d.part.mesh.indices.len().to_le_bytes());
        h.update(&d.part.mesh.vertices.len().to_le_bytes());
        h.update(&[u8::from(d.part.material.blend), u8::from(d.write_depth)]);
        let mut u = scene.uniforms(d);
        u[12][3] = 0.; // keep a stable key while time advances
        h.update(bytemuck::cast_slice(&u));
        for image in d.part.material.maps.iter().flatten() {
            h.update(&image.width().to_le_bytes());
            h.update(&image.height().to_le_bytes());
        }
    }
    Ok(Some(
        dir.join(format!("scene-{}.json", h.finalize().to_hex())),
    ))
}

fn choose(scene: &Scene, adapter: Option<&Gpu>, opt: &Options) -> Result<NativeScene> {
    let specialized = scene.shaders();
    let generic = scene.shaders_for(false);
    let cpu = opt.verify.then(|| scene.render_cpu());
    let mut first_gpu = None;
    let mut prepare = |name: &str, compare: bool| -> Result<(NativeScene, u8)> {
        let shaders = match name {
            GENERIC => &generic,
            SPECIALIZED => &specialized,
            _ => anyhow::bail!("Unknown scene variant {name}"),
        };
        let mut session = NativeScene::build(scene, adapter, shaders, name)?;
        let mut delta = 0;
        if compare || cpu.is_some() {
            let frame = session.run()?;
            if let Some(reference) = &cpu {
                let diff = frame.compare(reference)?;
                ensure!(diff.passes(), "{name} failed CPU verification, {diff:?}");
                session.verification = Some(diff);
            }
            if compare {
                if let Some(reference) = &first_gpu {
                    let diff = frame.compare(reference)?;
                    ensure!(
                        diff.max_channel_error <= 3 && diff.max_depth_error <= 2e-5,
                        "Candidate and baseline outputs differ, {diff:?}"
                    );
                    delta = diff.max_channel_error;
                } else {
                    first_gpu = Some(frame);
                }
            }
        }
        Ok((session, delta))
    };
    if opt.tune == Tune::Baseline || specialized == generic {
        let mut result = prepare(GENERIC, false)?.0;
        if opt.tune == Tune::Baseline {
            result.report.source = "baseline";
        }
        return Ok(result);
    }
    let [w, h] = scene.raster_size();
    let bytes: usize = scene
        .draws
        .iter()
        .map(|d| {
            d.part.mesh.vertices.len() * 64
                + d.part.mesh.indices.len() * 4
                + d.part
                    .material
                    .maps
                    .iter()
                    .flatten()
                    .map(|img| img.as_raw().len())
                    .sum::<usize>()
        })
        .sum();
    // Avoid creating two simultaneous pipelines and attachments for very large scenes.
    if opt.tune == Tune::Off
        || (opt.tune == Tune::Auto
            && (bytes > 128 * 1024 * 1024 || !(65_536..=8_388_608).contains(&(w * h))))
    {
        return prepare(SPECIALIZED, false)
            .or_else(|_| prepare(GENERIC, false))
            .map(|x| x.0);
    }
    let cache = cache_path(scene, adapter, opt, &specialized)?;
    if opt.tune == Tune::Auto
        && let Some(path) = &cache
        && let Ok(data) = fs::read(path)
        && let Ok(label) = serde_json::from_slice::<String>(&data)
        && let Ok((mut session, _)) = prepare(&label, false)
    {
        session.report.source = "cache";
        return Ok(session);
    }
    let mut accepted = vec![];
    let mut rejected = vec![];
    for name in [GENERIC, SPECIALIZED] {
        match prepare(name, true) {
            Ok((session, delta)) => {
                accepted.push((session, delta, Vec::with_capacity(opt.samples)))
            }
            Err(e) => rejected.push(format!("{name} {e:#}")),
        }
    }
    ensure!(
        !accepted.is_empty(),
        "No scene variant passed validation, {rejected:?}"
    );
    let n = accepted.len();
    for round in 0..opt.samples + 3 {
        for i in 0..n {
            let (session, _, times) = &mut accepted[(i + round) % n];
            let us = session.measure()?;
            if round >= 3 {
                times.push(us);
            }
        }
    }
    let mut best = None;
    let mut trials = vec![];
    let mut fastest = f64::INFINITY;
    for (session, delta, times) in accepted {
        let timing = Timing::summarize(times, 1)?;
        let time = timing.median_us;
        trials.push(Trial {
            name: session.report.selected.clone(),
            timing,
            max_abs_error: f32::from(delta) / 255.,
        });
        if time < fastest {
            best = Some(session);
            fastest = time;
        }
    }
    let mut session = best.unwrap();
    session.report.trials = trials;
    session.report.rejected = rejected;
    session.report.source = if opt.verify {
        "measured_cpu_checked"
    } else {
        "measured_gpu_checked"
    };
    if let Some(path) = cache
        && let Err(e) = store(&path, &serde_json::to_string(&session.report.selected)?)
    {
        eprintln!("Could not write scene cache {}. {e}", path.display());
    }
    Ok(session)
}
