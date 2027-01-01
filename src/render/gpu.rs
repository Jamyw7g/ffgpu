//! Offscreen rasterization. Keep the pipeline, bind group and textures alive across frames.
use super::{Picture, RgbaImage};
use crate::{Gpu, Options, Report, Timing, gpu::Timer};
use anyhow::{Context, Result, bail, ensure};
use wgpu::{self as w, TextureUsages as Tex};

const FORMAT: w::TextureFormat = w::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy)]
enum Inputs<'a> {
    Pixels(&'a [RgbaImage], &'a Options),
    Textures(&'a [&'a w::Texture]),
}

pub struct RenderSession {
    gpu: Gpu,
    pipeline: w::RenderPipeline,
    textures: Vec<w::Texture>,
    owns_inputs: bool,
    bind: Option<w::BindGroup>,
    target: w::Texture,
    view: w::TextureView,
    pub(super) report: Report,
    pub(super) verified_error: Option<u8>,
}

fn layout(row: u32) -> w::TexelCopyBufferLayout {
    w::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(row),
        rows_per_image: None,
    }
}

impl Gpu {
    pub fn prepare_render(&self, picture: &Picture, images: &[RgbaImage]) -> Result<RenderSession> {
        self.prepare_render_with_options(picture, images, &Options::default())
    }

    pub fn prepare_render_with_options(
        &self,
        picture: &Picture,
        images: &[RgbaImage],
        options: &Options,
    ) -> Result<RenderSession> {
        picture.check_inputs(images)?;
        self.create_render(picture, Inputs::Pixels(images, options))
    }

    /// Bind sampled RGBA8 textures from this device without staging through CPU memory.
    /// Texture handles are retained. Preparation specializes by size and never draws.
    pub fn prepare_render_textures(
        &self,
        picture: &Picture,
        inputs: &[&w::Texture],
    ) -> Result<RenderSession> {
        ensure!(
            inputs.len() == picture.slots.len(),
            "The program requires {} textures",
            picture.slots.len()
        );
        for tex in inputs {
            ensure!(
                tex.format() == FORMAT
                    && tex.dimension() == w::TextureDimension::D2
                    && tex.sample_count() == 1
                    && tex.depth_or_array_layers() == 1
                    && tex.usage().contains(Tex::TEXTURE_BINDING),
                "Post-processing requires a sampleable single-layer, single-sample 2D RGBA8 UNORM texture"
            );
            super::check_size(tex.width(), tex.height())?;
        }
        self.create_render(picture, Inputs::Textures(inputs))
    }

    fn create_render(&self, picture: &Picture, inputs: Inputs<'_>) -> Result<RenderSession> {
        let device = &self.device;
        let [width, height] = picture.size;
        let limit = device.limits().max_texture_dimension_2d;
        let sizes: Vec<_> = match inputs {
            Inputs::Pixels(images, _) => images.iter().map(RgbaImage::dimensions).collect(),
            Inputs::Textures(textures) => {
                textures.iter().map(|t| (t.width(), t.height())).collect()
            }
        };
        ensure!(
            width.max(height) <= limit && sizes.iter().all(|&(w, h)| w.max(h) <= limit),
            "This device supports image dimensions up to {limit}"
        );
        let scope = device.push_error_scope(w::ErrorFilter::Validation);
        let texture = |width, height, usage| {
            device.create_texture(&w::TextureDescriptor {
                label: None,
                size: w::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let target = texture(
            width,
            height,
            Tex::RENDER_ATTACHMENT | Tex::COPY_SRC | Tex::TEXTURE_BINDING,
        );
        let view = target.create_view(&Default::default());
        let textures: Vec<_> = match inputs {
            Inputs::Pixels(_, _) => sizes
                .iter()
                .map(|&(w, h)| texture(w, h, Tex::TEXTURE_BINDING | Tex::COPY_DST))
                .collect(),
            Inputs::Textures(external) => external.iter().map(|t| (*t).clone()).collect(),
        };
        if let Some(err) = pollster::block_on(scope.pop()) {
            bail!("{err}");
        }
        if let Inputs::Pixels(images, _) = inputs {
            for (img, tex) in images.iter().zip(&textures) {
                self.queue.write_texture(
                    tex.as_image_copy(),
                    img.as_raw(),
                    layout(img.width() * 4),
                    tex.size(),
                );
            }
        }
        let build = |name: &str, source: &str| -> Result<RenderSession> {
            let scope = device.push_error_scope(w::ErrorFilter::Validation);
            let shader = |source: &str| {
                device.create_shader_module(w::ShaderModuleDescriptor {
                    label: None,
                    source: w::ShaderSource::Wgsl(source.into()),
                })
            };
            let vertex = shader(picture.vertex_wgsl());
            let fragment = shader(source);
            if let Some(err) = pollster::block_on(scope.pop()) {
                bail!("{err}");
            }
            let scope = device.push_error_scope(w::ErrorFilter::Validation);
            let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
                label: Some("FFGPU picture"),
                layout: None,
                vertex: w::VertexState {
                    module: &vertex,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(w::FragmentState {
                    module: &fragment,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    targets: &[Some(w::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: w::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                multisample: Default::default(),
                depth_stencil: None,
                multiview_mask: None,
                cache: None,
            });
            if let Some(err) = pollster::block_on(scope.pop()) {
                bail!("{err}");
            }
            let scope = device.push_error_scope(w::ErrorFilter::Validation);
            let bind = (!textures.is_empty()).then(|| {
                let views: Vec<_> = textures
                    .iter()
                    .map(|t| t.create_view(&Default::default()))
                    .collect();
                let entries: Vec<_> = picture
                    .slots
                    .iter()
                    .zip(&views)
                    .map(|(&slot, view)| w::BindGroupEntry {
                        binding: u32::from(slot),
                        resource: w::BindingResource::TextureView(view),
                    })
                    .collect();
                device.create_bind_group(&w::BindGroupDescriptor {
                    label: None,
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &entries,
                })
            });
            if let Some(err) = pollster::block_on(scope.pop()) {
                bail!("{err}");
            }
            Ok(RenderSession {
                gpu: self.clone(),
                pipeline,
                textures: textures.clone(),
                owns_inputs: matches!(inputs, Inputs::Pixels(..)),
                bind,
                target: target.clone(),
                view: view.clone(),
                report: Report {
                    kind: "render",
                    source: "static",
                    selected: name.into(),
                    baseline: "generic".into(),
                    trials: vec![],
                    rejected: vec![],
                },
                verified_error: None,
            })
        };
        match inputs {
            Inputs::Pixels(images, options) => {
                super::tune::choose(self, picture, images, options, build)
            }
            Inputs::Textures(_) if sizes.is_empty() => build("generic", &picture.fragment_wgsl()),
            Inputs::Textures(_) => build("sized", &picture.fragment(Some(&sizes))),
        }
    }
}

impl RenderSession {
    pub(crate) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    /// The initial frame's maximum difference in 8-bit channels, if verification was requested.
    pub fn verified_error(&self) -> Option<u8> {
        self.verified_error
    }

    /// Update input pixels without creating new GPU resources.
    pub fn upload(&mut self, images: &[RgbaImage]) -> Result<()> {
        ensure!(
            self.owns_inputs,
            "External textures are managed by the upstream renderer. Do not overwrite them with upload"
        );
        ensure!(
            images.len() == self.textures.len()
                && images
                    .iter()
                    .zip(&self.textures)
                    .all(|(img, tex)| img.dimensions() == (tex.width(), tex.height())),
            "The image count or dimensions changed. Create a new RenderSession"
        );
        for (img, tex) in images.iter().zip(&self.textures) {
            self.gpu.queue.write_texture(
                tex.as_image_copy(),
                img.as_raw(),
                layout(img.width() * 4),
                tex.size(),
            );
        }
        Ok(())
    }

    /// The output texture can be sampled by another pass on the same device.
    pub fn color(&self) -> &w::Texture {
        &self.target
    }

    /// Record one filter pass after e.g. SceneSession::encode in a shared encoder.
    pub fn encode(&self, encoder: &mut w::CommandEncoder) {
        self.encode_timed(encoder, None);
    }

    pub(super) fn encode_timed(
        &self,
        encoder: &mut w::CommandEncoder,
        query: Option<&w::QuerySet>,
    ) {
        self.encode_stage(encoder, query, true, true);
    }
    pub(crate) fn encode_stage(
        &self,
        encoder: &mut w::CommandEncoder,
        query: Option<&w::QuerySet>,
        first: bool,
        last: bool,
    ) {
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("FFGPU picture"),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &self.view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                    store: w::StoreOp::Store,
                },
            })],
            timestamp_writes: query.map(|set| w::RenderPassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: first.then_some(0),
                end_of_pass_write_index: last.then_some(1),
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        if let Some(bind) = &self.bind {
            pass.set_bind_group(0, bind, &[]);
        }
        pass.draw(0..3, 0..1);
    }

    /// Submit one render pass and keep the result on the device.
    pub fn draw(&self) -> &w::Texture {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        &self.target
    }

    /// Rasterize, then copy back tightly packed rows without GPU row padding.
    pub fn run(&self) -> Result<RgbaImage> {
        self.readback(true)
    }

    /// Read the last submitted result without rendering it a second time.
    pub fn read(&self) -> Result<RgbaImage> {
        self.readback(false)
    }

    fn readback(&self, draw: bool) -> Result<RgbaImage> {
        let (w, h) = (self.target.width(), self.target.height());
        let row = w * 4;
        let pitch = row.next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let len = u64::from(pitch) * u64::from(h);
        ensure!(
            len <= self.gpu.device.limits().max_buffer_size,
            "Device readback buffer is too small"
        );
        let staging = self
            .gpu
            .buffer(len, w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        if draw {
            self.encode(&mut encoder);
        }
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &staging,
                layout: layout(pitch),
            },
            self.target.size(),
        );
        self.gpu.queue.submit([encoder.finish()]);
        let mut bytes = self.gpu.map::<u8>(&staging)?;
        if row != pitch {
            for y in 1..h {
                let start = (y * pitch) as usize;
                bytes.copy_within(start..start + row as usize, (y * row) as usize);
            }
            bytes.truncate((row * h) as usize);
        }
        RgbaImage::from_raw(w, h, bytes).context("Could not create an image from GPU pixels")
    }

    /// Time complete, separate render passes, excluding uploads and readback.
    pub fn benchmark(&self, samples: usize) -> Result<Timing> {
        ensure!(
            (3..=101).contains(&samples),
            "Drawing requires 3 to 101 timing samples"
        );
        let timer = Timer::new(&self.gpu);
        let time = || timer.measure("render", 1, |encoder, q| self.encode_timed(encoder, q));
        for _ in 0..3 {
            time()?;
        }
        let times = (0..samples).map(|_| time()).collect::<Result<_>>()?;
        Timing::summarize(times, 1)
    }
}
