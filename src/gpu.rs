//! Native execution through wgpu. Pipelines, bindings and device buffers survive runs.
use crate::{cpu, ir::*, plan::*, shader::*};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, sync::mpsc, time::Instant};
use wgpu::{self as w, BufferUsages as Usage};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
pub enum Backend {
    #[default]
    Auto,
    Metal,
    Vulkan,
    D3d,
    Opengl,
}

#[derive(Clone)]
pub struct Gpu {
    pub name: String,
    pub backend: String,
    pub(crate) fingerprint: String,
    pub(crate) device: w::Device,
    pub(crate) queue: w::Queue,
    timestamps: bool,
}

#[derive(Clone)]
pub(crate) struct Pipeline {
    pub schedule: Schedule,
    pipeline: w::ComputePipeline,
    bind: w::BindGroup,
    grid: [u32; 3],
}

impl Pipeline {
    fn encode(&self, pass: &mut w::ComputePass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        let [x, y, z] = self.grid;
        pass.dispatch_workgroups(x, y, z);
    }
}

impl Gpu {
    pub fn open(backend: Backend) -> Result<Self> {
        let mut desc = w::InstanceDescriptor::new_without_display_handle();
        desc.backends = match backend {
            Backend::Auto => w::Backends::PRIMARY | w::Backends::GL,
            Backend::Metal => w::Backends::METAL,
            Backend::Vulkan => w::Backends::VULKAN,
            Backend::D3d => w::Backends::DX12,
            Backend::Opengl => w::Backends::GL,
        };
        ensure!(
            desc.backends
                .intersects(w::Instance::enabled_backend_features()),
            "The {backend:?} backend is not enabled on this platform"
        );
        let instance = w::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&w::RequestAdapterOptions {
            power_preference: w::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context("No GPU device is available")?;
        let info = adapter.get_info();
        let features = adapter.features() & w::Features::TIMESTAMP_QUERY;
        let timestamps = !features.is_empty();
        // Request the largest useful 2D surface and one padded RGBA8/D32 readback.
        // Buffer creation is still lazy. Leave unrelated compute limits unchanged.
        let available = adapter.limits();
        let side = available
            .max_texture_dimension_2d
            .min(crate::render::MAX_DIMENSION);
        let required_limits = w::Limits {
            max_texture_dimension_2d: side,
            max_buffer_size: available
                .max_buffer_size
                .min(crate::render::MAX_IMAGE_BYTES),
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
            required_features: features,
            required_limits,
            ..Default::default()
        }))
        .context("Could not create the GPU device")?;
        let fingerprint = format!(
            "{info:?} {:?} {} {} {timestamps}",
            device.limits(),
            std::env::consts::OS,
            env!("CARGO_PKG_VERSION")
        );
        Ok(Self {
            name: info.name,
            backend: format!("{:?}", info.backend),
            fingerprint,
            device,
            queue,
            timestamps,
        })
    }

    /// Use the same device for pipelines that consume RenderSession::draw textures.
    pub fn device(&self) -> &w::Device {
        &self.device
    }

    pub fn queue(&self) -> &w::Queue {
        &self.queue
    }

    pub fn timer(&self) -> &'static str {
        if self.timestamps {
            "gpu_timestamp"
        } else {
            "wall_sync"
        }
    }

    pub(crate) fn buffer(&self, size: u64, usage: Usage) -> w::Buffer {
        self.device.create_buffer(&w::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    }
    fn wait(&self) -> Result<()> {
        self.device.poll(w::PollType::wait_indefinitely())?;
        Ok(())
    }
    pub(crate) fn map<T: bytemuck::Pod>(&self, buffer: &w::Buffer) -> Result<Vec<T>> {
        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::sync_channel(1);
        slice.map_async(w::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.wait()?;
        rx.recv()??;
        let values = bytemuck::cast_slice(&slice.get_mapped_range()?).to_vec();
        buffer.unmap();
        Ok(values)
    }
    pub(crate) fn pipeline(
        &self,
        plan: &Plan<'_>,
        s: &Stage,
        k: &Kernel,
        buffers: &[w::Buffer],
    ) -> Result<Pipeline> {
        let scope = self.device.push_error_scope(w::ErrorFilter::Validation);
        let shader = self.device.create_shader_module(w::ShaderModuleDescriptor {
            label: None,
            source: w::ShaderSource::Wgsl((&k.wgsl).into()),
        });
        if let Some(err) = pollster::block_on(scope.pop()) {
            bail!("{err}");
        }
        let scope = self.device.push_error_scope(w::ErrorFilter::Validation);
        let pipeline = self
            .device
            .create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &shader,
                entry_point: Some("main"),
                compilation_options: w::PipelineCompilationOptions {
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            });
        if let Some(err) = pollster::block_on(scope.pop()) {
            bail!("{err}");
        }
        let entries: Vec<_> = s
            .inputs
            .iter()
            .chain([&s.output])
            .enumerate()
            .map(|(i, &id)| w::BindGroupEntry {
                binding: i as u32,
                resource: w::BindingResource::Buffer(w::BufferBinding {
                    buffer: &buffers[plan.slots[&id]],
                    offset: 0,
                    size: w::BufferSize::new(plan.graph.shape(id).bytes()),
                }),
            })
            .collect();
        let scope = self.device.push_error_scope(w::ErrorFilter::Validation);
        let bind = self.device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        if let Some(err) = pollster::block_on(scope.pop()) {
            bail!("{err}");
        }
        Ok(Pipeline {
            schedule: k.schedule,
            pipeline,
            bind,
            grid: k.dispatch,
        })
    }
    pub(crate) fn dispatch(&self, steps: &[Pipeline]) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            for step in steps {
                step.encode(&mut pass);
            }
        }
        self.queue.submit([encoder.finish()]);
    }
    pub(crate) fn read(&self, buffer: &w::Buffer, bytes: u64) -> Result<Vec<f32>> {
        let staging = self.buffer(bytes, Usage::MAP_READ | Usage::COPY_DST);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, bytes);
        self.queue.submit([encoder.finish()]);
        self.map(&staging)
    }
}

pub(crate) struct Timer<'a> {
    gpu: &'a Gpu,
    query: Option<(w::QuerySet, w::Buffer, w::Buffer)>,
}
impl<'a> Timer<'a> {
    pub fn new(gpu: &'a Gpu) -> Self {
        let query = gpu.timestamps.then(|| {
            (
                gpu.device.create_query_set(&w::QuerySetDescriptor {
                    label: None,
                    ty: w::QueryType::Timestamp,
                    count: 2,
                }),
                gpu.buffer(16, Usage::QUERY_RESOLVE | Usage::COPY_SRC),
                gpu.buffer(16, Usage::MAP_READ | Usage::COPY_DST),
            )
        });
        Self { gpu, query }
    }
    pub fn time(&self, steps: &[Pipeline], repeats: u32) -> Result<f64> {
        self.measure(&steps[0].schedule.label(), repeats, |encoder, query| {
            let timestamp_writes = query.map(|set| w::ComputePassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            });
            let mut pass = encoder.begin_compute_pass(&w::ComputePassDescriptor {
                timestamp_writes,
                label: None,
            });
            for _ in 0..repeats {
                for pipeline in steps {
                    pipeline.encode(&mut pass);
                }
            }
        })
    }
    pub(crate) fn measure(
        &self,
        label: &str,
        repeats: u32,
        record: impl FnOnce(&mut w::CommandEncoder, Option<&w::QuerySet>),
    ) -> Result<f64> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        record(&mut encoder, self.query.as_ref().map(|q| &q.0));
        let commands = encoder.finish();
        let t = Instant::now();
        self.gpu.queue.submit([commands]);
        self.gpu.wait()?;
        let wall = t.elapsed().as_secs_f64() * 1e6;
        let us = if let Some((query, resolved, read)) = &self.query {
            // Resolve only after the measured pass has completed. Some Metal drivers
            // otherwise return a previous counter sample when reusing a query set.
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            encoder.resolve_query_set(query, 0..2, resolved, 0);
            encoder.copy_buffer_to_buffer(resolved, 0, read, 0, 16);
            self.gpu.queue.submit([encoder.finish()]);
            let ticks = self.gpu.map::<u64>(read)?;
            let elapsed = ticks[1].wrapping_sub(ticks[0]);
            ensure!(elapsed < (1 << 62), "GPU timestamps are out of order");
            elapsed as f64 * self.gpu.queue.get_timestamp_period() as f64 * 1e-3
        } else {
            wall
        };
        if std::env::var_os("FFGPU_TIMING_TRACE").is_some() {
            eprintln!("{label} x{repeats} gpu={us:.2} wall={wall:.2}");
        }
        Ok(us / f64::from(repeats))
    }
    pub fn calibrate(&self, steps: &[Pipeline]) -> Result<u32> {
        self.gpu.dispatch(steps);
        self.gpu.wait()?;
        let mut batch = 1;
        // Ramp up from an idle device before timing. Keep each submission short.
        for _ in 0..4 {
            let sample = self.time(steps, batch)?;
            batch = (800.0 / sample.max(0.1)).ceil().clamp(1., 64.) as u32;
            if sample >= 5_000. {
                break;
            }
        }
        Ok(batch)
    }
}

#[derive(Debug, Serialize)]
pub struct Timing {
    pub median_us: f64,
    pub min_us: f64,
    pub max_us: f64,
    pub samples: usize,
    pub batch: u32,
}

impl Timing {
    pub(crate) fn summarize(mut times: Vec<f64>, batch: u32) -> Result<Self> {
        times.sort_by(f64::total_cmp);
        let n = times.len();
        let median_us = (times[n / 2] + times[(n - 1) / 2]) * 0.5;
        ensure!(
            median_us.is_finite() && median_us > 0.,
            "Insufficient device timer precision"
        );
        Ok(Self {
            median_us,
            min_us: times[0],
            max_us: times[n - 1],
            samples: n,
            batch,
        })
    }
}

pub struct Session {
    pub(crate) gpu: Gpu,
    pub(crate) buffers: Vec<w::Buffer>,
    pub(crate) steps: Vec<Pipeline>,
    pub(crate) reports: Vec<crate::tune::Report>,
    pub(crate) comparison: crate::tune::Comparison,
    inputs: BTreeMap<String, (usize, usize)>,
    output: usize,
    readback: w::Buffer,
}
impl Session {
    pub(crate) fn allocate(gpu: &Gpu, p: &Plan<'_>, data: &Data) -> Result<Self> {
        p.graph.validate_data(data)?;
        let scope = gpu.device.push_error_scope(w::ErrorFilter::OutOfMemory);
        let buffers: Vec<_> = p
            .slot_bytes
            .iter()
            .map(|&n| gpu.buffer(n, Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST))
            .collect();
        let readback = gpu.buffer(
            p.graph.output_shape().bytes(),
            Usage::MAP_READ | Usage::COPY_DST,
        );
        if let Some(err) = pollster::block_on(scope.pop()) {
            bail!("{err}");
        }
        let mut inputs = BTreeMap::new();
        for (&id, &slot) in &p.slots {
            let op = p.graph.op(id);
            if let Op::Input(name) = op {
                inputs.insert(name.clone(), (slot, p.graph.size(id) as usize));
                gpu.queue
                    .write_buffer(&buffers[slot], 0, bytemuck::cast_slice(&data[name]));
            } else if op.is_input() {
                gpu.queue.write_buffer(
                    &buffers[slot],
                    0,
                    bytemuck::cast_slice(&cpu::input(op, data)),
                );
            }
        }
        Ok(Self {
            gpu: gpu.clone(),
            buffers,
            steps: vec![],
            reports: vec![],
            inputs,
            comparison: Default::default(),
            output: p.slots[&p.graph.output],
            readback,
        })
    }
    pub fn write(&mut self, name: &str, values: &[f32]) -> Result<()> {
        let &(slot, n) = self
            .inputs
            .get(name)
            .with_context(|| format!("Input {name} not found"))?;
        ensure!(values.len() == n, "{name} requires {n} elements");
        ensure!(
            values.iter().all(|v| v.is_finite()),
            "Input {name} must contain finite numbers"
        );
        self.gpu
            .queue
            .write_buffer(&self.buffers[slot], 0, bytemuck::cast_slice(values));
        Ok(())
    }
    pub fn reports(&self) -> &[crate::tune::Report] {
        &self.reports
    }
    pub fn comparison(&self) -> &crate::tune::Comparison {
        &self.comparison
    }
    pub fn schedules(&self) -> Vec<Schedule> {
        self.steps.iter().map(|step| step.schedule).collect()
    }
    pub fn run(&mut self) -> Result<Vec<f32>> {
        let gpu = &self.gpu;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            for step in &self.steps {
                step.encode(&mut pass);
            }
        }
        encoder.copy_buffer_to_buffer(
            &self.buffers[self.output],
            0,
            &self.readback,
            0,
            self.readback.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let out = gpu.map::<f32>(&self.readback)?;
        ensure!(
            out.iter().all(|f| f.is_finite()),
            "GPU produced a non-finite value. Check the inputs and function domains"
        );
        Ok(out)
    }
    pub fn benchmark(&mut self, samples: usize) -> Result<Timing> {
        ensure!(
            !self.steps.is_empty(),
            "The program has only inputs and no work to dispatch"
        );
        ensure!(
            (1..=101).contains(&samples),
            "Sample count must be between 1 and 101"
        );
        let timer = Timer::new(&self.gpu);
        let batch = timer.calibrate(&self.steps)?;
        let times = (0..samples)
            .map(|_| timer.time(&self.steps, batch))
            .collect::<Result<_>>()?;
        Timing::summarize(times, batch)
    }
}
