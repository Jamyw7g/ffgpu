//! Per-device and per-shape empirical search. Cache labels, never executable binaries.
use crate::{cpu, gpu::*, ir::*, plan::*, shader::*};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Tune {
    Off,
    Baseline,
    #[default]
    Auto,
    Refresh,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub tune: Tune,
    pub cache: Option<PathBuf>,
    pub verify: bool,
    pub samples: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            tune: Tune::Auto,
            cache: Some(".ffgpu".into()),
            verify: false,
            samples: 7,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Trial {
    pub name: String,
    pub timing: Timing,
    pub max_abs_error: f32,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub kind: &'static str,
    pub source: &'static str,
    pub selected: String,
    pub baseline: String,
    pub trials: Vec<Trial>,
    pub rejected: Vec<String>,
}

fn cache_path(gpu: &Gpu, g: &Graph, graph: &[Vec<Kernel>], dir: &Path) -> PathBuf {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ffgpu-autotune-v4");
    hash.update(gpu.fingerprint.as_bytes());
    // Equal element counts can produce identical flat shaders for different shapes.
    for (node, &live) in g.nodes.iter().zip(&g.live) {
        if live {
            hash.update(&[node.shape.dims().len() as u8]);
            for dim in node.shape.dims() {
                hash.update(&dim.to_le_bytes());
            }
        }
    }
    for k in graph.iter().flatten() {
        hash.update(k.schedule.label().as_bytes());
        hash.update(k.wgsl.as_bytes());
    }
    dir.join(format!("{}.json", hash.finalize().to_hex()))
}

pub(crate) fn store(path: &Path, label: &str) -> Result<()> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    fs::create_dir_all(path.parent().context("Missing cache directory")?)?;
    let tmp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&tmp, label)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn costly(g: &Graph, s: &Stage) -> bool {
    let cost = match s.core.map(|x| g.op(x)) {
        Some(Op::Matmul(a, _)) => u64::from(g.size(s.output)) * u64::from(g.shape(*a).last()),
        Some(Op::Reduce { x, .. } | Op::Softmax(x)) => u64::from(g.size(*x)),
        _ => u64::from(g.size(s.output)),
    };
    cost >= 65536
}

impl Session {
    fn search(
        &self,
        p: &Plan<'_>,
        stage: &Stage,
        kernels: &[Kernel],
        expected: Option<&Vec<f32>>,
        samples: usize,
        report: &mut Report,
    ) -> Result<Pipeline> {
        let gpu = &self.gpu;
        let out = &self.buffers[p.slots[&stage.output]];
        let bytes = p.graph.shape(stage.output).bytes();
        let mut baseline = None;
        let mut accepted = Vec::new();
        let timer = Timer::new(gpu);
        let simple = stage.baseline(p.graph);
        let mut order: Vec<_> = kernels.iter().collect();
        order.sort_by_key(|k| k.schedule != simple);
        for k in order {
            let try_one = || -> Result<_> {
                let step = gpu.pipeline(p, stage, k, &self.buffers)?;
                gpu.dispatch(std::slice::from_ref(&step));
                let result = gpu.read(out, bytes)?;
                ensure!(result.iter().all(|v| v.is_finite()), "Non-finite result");
                let error = if let Some(reference) = expected.or(baseline.as_ref()) {
                    cpu::compare(&result, reference)?
                } else {
                    0.
                };
                Ok((step, result, error))
            };
            match try_one() {
                Ok((step, result, error)) => {
                    if expected.is_none() && baseline.is_none() {
                        baseline = Some(result);
                    }
                    accepted.push((step, error, Vec::with_capacity(samples)));
                }
                Err(e) => report
                    .rejected
                    .push(format!("{}: {e:#}", k.schedule.label())),
            }
        }
        ensure!(
            !accepted.is_empty(),
            "No candidate passed validation, {:?}",
            report.rejected
        );
        let warm = accepted
            .iter()
            .find(|(step, ..)| step.schedule == kernels[0].schedule)
            .unwrap_or(&accepted[0]);
        let batch = timer.calibrate(std::slice::from_ref(&warm.0))?;
        // Rotate the starting candidate so warm caches don't always favor the last one.
        let count = accepted.len();
        for sample in 0..samples {
            for j in 0..count {
                let (step, _, times) = &mut accepted[(sample + j) % count];
                times.push(timer.time(std::slice::from_ref(step), batch)?);
            }
        }
        let mut best = None;
        let mut fastest = f64::INFINITY;
        for (step, error, times) in accepted {
            let name = step.schedule.label();
            let timing = Timing::summarize(times, batch)?;
            if timing.median_us < fastest {
                fastest = timing.median_us;
                best = Some(step);
            }
            report.trials.push(Trial {
                name,
                timing,
                max_abs_error: error,
            });
        }
        best.context("No valid timing samples were available for tuning")
    }
}

#[derive(Debug, Serialize)]
pub struct GraphTrial {
    pub profiles: Vec<&'static str>,
    pub schedules: Vec<String>,
    pub timing: Timing,
}

#[derive(Default, Debug, Serialize)]
pub struct Comparison {
    pub trials: Vec<GraphTrial>,
    pub rejected: Vec<String>,
}

impl Session {
    // Check the complete graph too: the fastest isolated kernels need not make
    // the fastest sequence. The compared profiles share inputs, buffers and timer.
    fn select_graph(
        &mut self,
        p: &Plan<'_>,
        cpu_results: &BTreeMap<Id, Vec<f32>>,
        samples: usize,
    ) -> Result<()> {
        let gpu = &self.gpu;
        let mut profiles = vec![(
            vec!["searched"],
            self.steps.clone(),
            Vec::with_capacity(samples),
        )];
        let output = p.graph.output;
        let golden = if cpu_results.is_empty() {
            gpu.dispatch(&self.steps);
            Some(gpu.read(
                &self.buffers[p.slots[&output]],
                p.graph.output_shape().bytes(),
            )?)
        } else {
            None
        };
        let defaults = p.defaults();
        let baseline = p
            .stages
            .iter()
            .map(|s| s.baseline(p.graph))
            .collect::<Vec<_>>();
        for (name, choices) in [("baseline", baseline), ("static", defaults)] {
            if let Some((aliases, ..)) = profiles
                .iter_mut()
                .find(|(_, steps, _)| steps.iter().map(|s| s.schedule).eq(choices.iter().copied()))
            {
                aliases.push(name);
                continue;
            }
            let build = || -> Result<Vec<Pipeline>> {
                let mut steps = vec![];
                for (i, (&schedule, s)) in choices.iter().zip(&p.stages).enumerate() {
                    ensure!(
                        self.reports[i]
                            .trials
                            .iter()
                            .any(|t| t.name == schedule.label()),
                        "Stage {i} failed validation"
                    );
                    let step = if self.steps[i].schedule == schedule {
                        self.steps[i].clone()
                    } else {
                        gpu.pipeline(p, s, &lower(p.graph, s, schedule)?, &self.buffers)?
                    };
                    if let Some(expected) = cpu_results.get(&s.output) {
                        gpu.dispatch(std::slice::from_ref(&step));
                        let result = gpu.read(
                            &self.buffers[p.slots[&s.output]],
                            p.graph.shape(s.output).bytes(),
                        )?;
                        cpu::compare(&result, expected)?;
                    }
                    steps.push(step);
                }
                if let Some(reference) = &golden {
                    gpu.dispatch(&steps);
                    let result = gpu.read(
                        &self.buffers[p.slots[&output]],
                        p.graph.output_shape().bytes(),
                    )?;
                    cpu::compare(&result, reference)?;
                }
                Ok(steps)
            };
            match build() {
                Ok(steps) => profiles.push((vec![name], steps, Vec::with_capacity(samples))),
                Err(e) => self.comparison.rejected.push(format!("{name}: {e:#}")),
            }
        }
        let timer = Timer::new(gpu);
        let batch = timer.calibrate(&self.steps)?;
        let n = profiles.len();
        for i in 0..samples {
            for j in 0..n {
                let (_, steps, times) = &mut profiles[(i + j) % n];
                times.push(timer.time(steps, batch)?);
            }
        }
        let mut fastest = f64::INFINITY;
        for (profiles, steps, times) in profiles {
            let timing = Timing::summarize(times, batch)?;
            let schedules = steps.iter().map(|s| s.schedule.label()).collect();
            if timing.median_us < fastest {
                fastest = timing.median_us;
                self.steps = steps;
            }
            self.comparison.trials.push(GraphTrial {
                profiles,
                schedules,
                timing,
            });
        }
        for (step, report) in self.steps.iter().zip(&mut self.reports) {
            report.selected = step.schedule.label();
        }
        Ok(())
    }
}

impl Gpu {
    pub fn prepare(&self, p: &Plan<'_>, data: &Data, opt: &Options) -> Result<Session> {
        ensure!(
            (1..=101).contains(&opt.samples),
            "Sample count must be between 1 and 101"
        );
        let mut session = Session::allocate(self, p, data)?;
        if p.stages.is_empty() {
            return Ok(session);
        }
        let mut reference = BTreeMap::new();
        if opt.verify {
            let _ = cpu::evaluate(p.graph, data, |id, v| {
                if p.stages.iter().any(|s| s.output == id) {
                    reference.insert(id, v.to_vec());
                }
            })?;
        }
        let graph = p
            .stages
            .iter()
            .map(|s| {
                s.candidates(p.graph)
                    .into_iter()
                    .map(|c| lower(p.graph, s, c))
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        let path = opt
            .cache
            .as_ref()
            .map(|dir| cache_path(self, p.graph, &graph, dir));
        // Store all labels atomically: mixing individually cached stages could
        // reconstruct a graph that never passed the end-to-end comparison.
        let cached = if opt.tune == Tune::Auto {
            path.as_ref()
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
                .filter(|v| v.len() == graph.len())
                .and_then(|names| {
                    names
                        .iter()
                        .zip(&graph)
                        .zip(&p.stages)
                        .map(|((name, kernels), stage)| {
                            let k = kernels.iter().find(|k| k.schedule.label() == *name)?;
                            self.pipeline(p, stage, k, &session.buffers).ok()
                        })
                        .collect::<Option<Vec<_>>>()
                })
        } else {
            None
        };
        let search = opt.tune == Tune::Refresh
            || (opt.tune == Tune::Auto
                && cached.is_none()
                && p.stages.iter().any(|s| costly(p.graph, s)));
        for (i, (stage, kernels)) in p.stages.iter().zip(&graph).enumerate() {
            let simple = stage.baseline(p.graph);
            let mut report = Report {
                kind: stage.kind,
                baseline: simple.label(),
                selected: String::new(),
                source: "static",
                trials: vec![],
                rejected: vec![],
            };
            let step = if let Some(steps) = &cached {
                report.source = "cache";
                steps[i].clone()
            } else if search {
                report.source = if opt.verify {
                    "measured_cpu_checked"
                } else {
                    "measured_gpu_checked"
                };
                session
                    .search(
                        p,
                        stage,
                        kernels,
                        reference.get(&stage.output),
                        opt.samples,
                        &mut report,
                    )
                    .with_context(|| format!("Autotuning failed for stage {i}"))?
            } else if opt.tune == Tune::Baseline {
                report.source = "baseline";
                let k = kernels
                    .iter()
                    .find(|k| k.schedule == simple)
                    .context("Missing baseline schedule")?;
                self.pipeline(p, stage, k, &session.buffers)?
            } else {
                kernels
                    .iter()
                    .find_map(|k| match self.pipeline(p, stage, k, &session.buffers) {
                        Ok(step) => Some(step),
                        Err(e) => {
                            report
                                .rejected
                                .push(format!("{}: {e:#}", k.schedule.label()));
                            None
                        }
                    })
                    .with_context(|| format!("Could not build stage {i}, {:?}", report.rejected))?
            };
            report.selected = step.schedule.label();
            if search || opt.verify {
                self.dispatch(std::slice::from_ref(&step));
                if let Some(expected) = reference.get(&stage.output) {
                    let actual = self.read(
                        &session.buffers[p.slots[&stage.output]],
                        p.graph.shape(stage.output).bytes(),
                    )?;
                    cpu::compare(&actual, expected)
                        .with_context(|| format!("Stage {i} failed CPU verification"))?;
                }
            }
            session.steps.push(step);
            session.reports.push(report);
        }
        if search {
            session.select_graph(p, &reference, opt.samples)?;
            let labels = session
                .steps
                .iter()
                .map(|s| s.schedule.label())
                .collect::<Vec<_>>();
            if let Some(path) = path
                && let Err(e) = store(&path, &serde_json::to_string(&labels)?)
            {
                eprintln!("Could not write tuning cache {}. {e}", path.display());
            }
        }
        Ok(session)
    }
}
