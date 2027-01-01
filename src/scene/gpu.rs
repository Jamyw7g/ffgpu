//! Indexed render pass with an optional GPU color/depth resolve. All resources stay resident.
use super::*;
use crate::{Gpu, Timing, gpu::Timer};
use anyhow::bail;
use std::collections::HashMap;
use wgpu::{self as w, BufferUsages as Buf, TextureUsages as Tex, util::DeviceExt};

const COLOR: w::TextureFormat = w::TextureFormat::Rgba8Unorm;
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

#[derive(Clone)]
struct Geometry {
    vertices: w::Buffer,
    indices: w::Buffer,
    count: u32,
}
struct Item {
    mesh: Geometry,
    pipeline: w::RenderPipeline,
    uniform: w::Buffer,
    group: w::BindGroup,
}

struct Resolve {
    color: w::TextureView,
    depth: w::TextureView,
    pipeline: w::RenderPipeline,
    group: w::BindGroup,
}

pub struct SceneSession {
    resolve: Option<Resolve>,
    gpu: Gpu,
    scene: Scene,
    items: Vec<Item>,
    color: w::Texture,
    depth: w::Texture,
    color_view: w::TextureView,
    depth_view: w::TextureView,
}
fn layout(row: u32) -> w::TexelCopyBufferLayout {
    w::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(row),
        rows_per_image: None,
    }
}
struct MeshState {
    blend: bool,
    depth: bool,
    write: bool,
}

fn pipeline(
    device: &w::Device,
    vs: &str,
    fs: &str,
    mesh: Option<MeshState>,
) -> Result<w::RenderPipeline> {
    let scope = device.push_error_scope(w::ErrorFilter::Validation);
    let module = |code: &str| {
        device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("FFGPU scene"),
            source: w::ShaderSource::Wgsl(code.into()),
        })
    };
    let vertex = module(vs);
    let fragment = module(fs);
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("{e}");
    }
    let scope = device.push_error_scope(w::ErrorFilter::Validation);
    let layout = [Some(w::VertexBufferLayout {
        array_stride: size_of::<mesh::Vertex>() as u64,
        step_mode: w::VertexStepMode::Vertex,
        attributes: &w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Float32x4,4=>Float32x4],
    })];
    let (label, buffers, blend, depth, write) = match mesh {
        Some(m) => (
            "FFGPU indexed mesh",
            layout.as_slice(),
            m.blend,
            m.depth,
            m.depth && m.write,
        ),
        None => ("FFGPU resolve", &[][..], false, false, true),
    };
    let pip = device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some(label),
        layout: None,
        vertex: w::VertexState {
            module: &vertex,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(w::FragmentState {
            module: &fragment,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format: COLOR,
                blend: blend.then_some(w::BlendState::ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(write),
            depth_compare: Some(if depth {
                w::CompareFunction::Less
            } else {
                w::CompareFunction::Always
            }),
            bias: Default::default(),
            stencil: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    if let Some(e) = pollster::block_on(scope.pop()) {
        bail!("{e}");
    }
    Ok(pip)
}

impl Gpu {
    pub fn prepare_scene(&self, scene: &Scene) -> Result<SceneSession> {
        self.prepare_scene_shaders(scene, &scene.shaders())
    }
    pub(super) fn prepare_scene_shaders(
        &self,
        scene: &Scene,
        shaders: &shader::Shaders,
    ) -> Result<SceneSession> {
        let device = &self.device;
        let limits = device.limits();
        let [w, h] = scene.size;
        let limit = limits.max_texture_dimension_2d;
        let [rw, rh] = scene.raster_size();
        ensure!(
            rw.max(rh) <= limit,
            "Maximum GPU render dimension is {limit}, requested {rw}×{rh} including supersampling"
        );
        for d in &scene.draws {
            let mesh = &d.part.mesh;
            ensure!(
                size_of_val(mesh.vertices.as_slice()) as u64 <= limits.max_buffer_size
                    && size_of_val(mesh.indices.as_slice()) as u64 <= limits.max_buffer_size,
                "Mesh exceeds the size limit for a single GPU buffer"
            );
            for image in d.part.material.maps.iter().flatten() {
                ensure!(
                    image.width().max(image.height()) <= limit,
                    "Maximum GPU texture dimension is {limit}"
                );
            }
        }
        let texture = |width, height, format, usage| {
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
                format,
                usage,
                view_formats: &[],
            })
        };
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&w::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };

        let mut pipelines = HashMap::new();
        for (d, &id) in scene.draws.iter().zip(&shaders.ids) {
            let key = (id, d.part.material.blend, d.write_depth);
            if let std::collections::hash_map::Entry::Vacant(e) = pipelines.entry(key) {
                e.insert(pipeline(
                    device,
                    &shaders.pairs[id].vertex,
                    &shaders.pairs[id].fragment,
                    Some(MeshState {
                        blend: key.1,
                        depth: scene.depth,
                        write: key.2,
                    }),
                )?);
            }
        }
        let resolve_pipeline = if scene.grid > 1 {
            Some(pipeline(
                device,
                shader::FULLSCREEN,
                &shader::resolve_shader(scene.grid, false),
                None,
            )?)
        } else {
            None
        };
        let scope = device.push_error_scope(w::ErrorFilter::Validation);
        let usage = Tex::RENDER_ATTACHMENT | Tex::COPY_SRC | Tex::TEXTURE_BINDING;
        let color = texture(w, h, COLOR, usage);
        let depth = texture(w, h, DEPTH, usage);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let resolve = if let Some(pipeline) = resolve_pipeline {
            let scratch = |format| {
                texture(
                    rw,
                    rh,
                    format,
                    Tex::RENDER_ATTACHMENT | Tex::TEXTURE_BINDING,
                )
                .create_view(&Default::default())
            };
            let color = scratch(COLOR);
            let depth = scratch(DEPTH);
            let group = device.create_bind_group(&w::BindGroupDescriptor {
                label: Some("FFGPU resolve inputs"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: w::BindingResource::TextureView(&color),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: w::BindingResource::TextureView(&depth),
                    },
                ],
            });
            Some(Resolve {
                color,
                depth,
                pipeline,
                group,
            })
        } else {
            None
        };
        let mut meshes = HashMap::new();
        let mut textures = HashMap::new();
        let mut items = vec![];
        for (d, &id) in scene.draws.iter().zip(&shaders.ids) {
            let part = &d.part;
            let mesh = meshes
                .entry(Arc::as_ptr(&part.mesh))
                .or_insert_with(|| Geometry {
                    vertices: buffer(bytemuck::cast_slice(&part.mesh.vertices), Buf::VERTEX),
                    indices: buffer(bytemuck::cast_slice(&part.mesh.indices), Buf::INDEX),
                    count: part.mesh.indices.len() as u32,
                })
                .clone();
            let uniform = buffer(
                bytemuck::cast_slice(&scene.uniforms(d)),
                Buf::UNIFORM | Buf::COPY_DST,
            );
            let pipeline = pipelines[&(id, part.material.blend, d.write_depth)].clone();
            let mut views = vec![];
            for (slot, used) in shaders.pairs[id].maps.into_iter().enumerate() {
                if !used {
                    continue;
                }
                let img = part.material.maps[slot].as_ref().unwrap();
                let view = textures.entry(Arc::as_ptr(img)).or_insert_with(|| {
                    let tex = texture(
                        img.width(),
                        img.height(),
                        COLOR,
                        Tex::TEXTURE_BINDING | Tex::COPY_DST,
                    );
                    self.queue.write_texture(
                        tex.as_image_copy(),
                        img.as_raw(),
                        layout(img.width() * 4),
                        tex.size(),
                    );
                    tex.create_view(&Default::default())
                });
                views.push((slot as u32 + 1, view.clone()));
            }
            let mut entries = vec![w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }];
            for (binding, view) in &views {
                entries.push(w::BindGroupEntry {
                    binding: *binding,
                    resource: w::BindingResource::TextureView(view),
                });
            }
            let group = device.create_bind_group(&w::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            items.push((
                d.slot,
                Item {
                    mesh,
                    pipeline,
                    uniform,
                    group,
                },
            ));
        }
        if let Some(e) = pollster::block_on(scope.pop()) {
            bail!("{e}");
        }
        items.sort_unstable_by_key(|(id, _)| *id);
        let items = items.into_iter().map(|(_, item)| item).collect();
        Ok(SceneSession {
            resolve,
            gpu: self.clone(),
            scene: scene.clone(),
            items,
            color,
            depth,
            color_view,
            depth_view,
        })
    }
}

impl SceneSession {
    pub(crate) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Update only the time word of each resident uniform buffer.
    pub fn set_time(&mut self, seconds: f32) -> Result<()> {
        self.scene.set_time(seconds)?;
        for item in &self.items {
            self.gpu
                .queue
                .write_buffer(&item.uniform, 12 * 16 + 12, bytemuck::bytes_of(&seconds));
        }
        Ok(())
    }
    pub fn set_camera(&mut self, eye: [f32; 3], target: [f32; 3]) -> Result<()> {
        self.scene.set_camera(eye, target)?;
        for d in &self.scene.draws {
            self.gpu.queue.write_buffer(
                &self.items[d.slot].uniform,
                0,
                bytemuck::cast_slice(&self.scene.uniforms(d)),
            );
        }
        Ok(())
    }
    pub fn scene(&self) -> &Scene {
        &self.scene
    }
    pub fn color(&self) -> &w::Texture {
        &self.color
    }
    pub fn depth(&self) -> &w::Texture {
        &self.depth
    }

    fn encode_pass(&self, encoder: &mut w::CommandEncoder, query: Option<&w::QuerySet>) {
        self.encode_stage(encoder, query, true);
    }
    pub(crate) fn encode_stage(
        &self,
        encoder: &mut w::CommandEncoder,
        query: Option<&w::QuerySet>,
        last: bool,
    ) {
        let [r, g, b, a] = self.scene.clear.to_array().map(f64::from);
        fn begin<'a>(
            encoder: &'a mut w::CommandEncoder,
            color: &w::TextureView,
            depth: &w::TextureView,
            clear: w::Color,
            query: Option<&w::QuerySet>,
            first: bool,
            last: bool,
        ) -> w::RenderPass<'a> {
            encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some(if first {
                    "FFGPU scene"
                } else {
                    "FFGPU resolve"
                }),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: color,
                    resolve_target: None,
                    depth_slice: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(clear),
                        store: w::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: w::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: query.map(|query_set| w::RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: first.then_some(0),
                    end_of_pass_write_index: last.then_some(1),
                }),
                ..Default::default()
            })
        }
        let clear = w::Color { r, g, b, a };
        let mut pass = if let Some(resolve) = &self.resolve {
            begin(
                encoder,
                &resolve.color,
                &resolve.depth,
                clear,
                query,
                true,
                false,
            )
        } else {
            begin(
                encoder,
                &self.color_view,
                &self.depth_view,
                clear,
                query,
                true,
                last,
            )
        };
        for d in &self.scene.draws {
            let item = &self.items[d.slot];
            pass.set_pipeline(&item.pipeline);
            pass.set_bind_group(0, &item.group, &[]);
            pass.set_vertex_buffer(0, item.mesh.vertices.slice(..));
            pass.set_index_buffer(item.mesh.indices.slice(..), w::IndexFormat::Uint32);
            pass.draw_indexed(0..item.mesh.count, 0, 0..1);
        }
        drop(pass);
        if let Some(resolve) = &self.resolve {
            let mut pass = begin(
                encoder,
                &self.color_view,
                &self.depth_view,
                clear,
                query.filter(|_| last),
                false,
                last,
            );
            pass.set_pipeline(&resolve.pipeline);
            pass.set_bind_group(0, &resolve.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
    /// Record the draw and optional resolve, allowing the host to chain more GPU work before submitting.
    pub fn encode(&self, encoder: &mut w::CommandEncoder) {
        self.encode_pass(encoder, None);
    }
    pub fn draw(&self) -> &w::Texture {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        &self.color
    }

    /// Draw and read both attachments, removing the per-row copy padding.
    pub fn run(&self) -> Result<Frame> {
        let [w, h] = self.scene.size;
        let pitch = (w * 4).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = u64::from(pitch) * u64::from(h);
        ensure!(
            size <= self.gpu.device.limits().max_buffer_size,
            "Device readback buffer is too small"
        );
        let read = || self.gpu.buffer(size, Buf::COPY_DST | Buf::MAP_READ);
        let (color, depth) = (read(), read());
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder);
        for (tex, buffer, aspect) in [
            (&self.color, &color, w::TextureAspect::All),
            (&self.depth, &depth, w::TextureAspect::DepthOnly),
        ] {
            encoder.copy_texture_to_buffer(
                w::TexelCopyTextureInfo {
                    aspect,
                    ..tex.as_image_copy()
                },
                w::TexelCopyBufferInfo {
                    buffer,
                    layout: layout(pitch),
                },
                tex.size(),
            );
        }
        self.gpu.queue.submit([encoder.finish()]);
        let mut bytes = self.gpu.map::<u8>(&color)?;
        let mut values = self.gpu.map::<f32>(&depth)?;
        for y in 1..h {
            let start = (pitch * y) as usize;
            let end = start + (w * 4) as usize;
            bytes.copy_within(start..end, (y * w * 4) as usize);
            values.copy_within(start / 4..end / 4, (y * w) as usize);
        }
        bytes.truncate((w * h * 4) as usize);
        values.truncate((w * h) as usize);
        Ok(Frame {
            color: RgbaImage::from_raw(w, h, bytes)
                .context("Incorrect GPU color image dimensions")?,
            depth: values,
        })
    }
    pub(super) fn measure(&self) -> Result<f64> {
        Timer::new(&self.gpu).measure("scene", 1, |encoder, q| self.encode_pass(encoder, q))
    }
    pub fn benchmark(&self, samples: usize) -> Result<Timing> {
        ensure!(
            (3..=101).contains(&samples),
            "Drawing requires 3 to 101 timing samples"
        );
        let timer = Timer::new(&self.gpu);
        let time = || timer.measure("scene", 1, |encoder, q| self.encode_pass(encoder, q));
        for _ in 0..3 {
            time()?;
        }
        let times = (0..samples).map(|_| time()).collect::<Result<_>>()?;
        Timing::summarize(times, 1)
    }
}
