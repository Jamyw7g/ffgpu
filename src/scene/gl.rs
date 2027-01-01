//! macOS has a native OpenGL 4.1 API but wgpu does not expose it. Render the same
//! generated GLSL in a private CGL context and restore the caller's previous context.
use super::*;
use crate::{Options, Report, Target, Timing, Tune, backend::translate_shader, render::Picture};

use glow::{self as gl, HasContext};
use naga::ShaderStage;
use std::{
    collections::HashMap,
    ffi::{CString, c_char, c_void},
    ptr,
    time::Instant,
};

type Handle = *mut c_void;
#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLChoosePixelFormat(attrs: *const u32, format: *mut Handle, count: *mut i32) -> i32;
    fn CGLCreateContext(format: Handle, share: Handle, context: *mut Handle) -> i32;
    fn CGLReleasePixelFormat(format: Handle);
    fn CGLReleaseContext(context: Handle);
    fn CGLRetainContext(context: Handle) -> Handle;
    fn CGLGetCurrentContext() -> Handle;
    fn CGLSetCurrentContext(context: Handle) -> i32;
    fn dlsym(handle: Handle, symbol: *const c_char) -> *const c_void;
}
struct ContextHandle(Handle);
struct Current(Handle);
impl Drop for ContextHandle {
    fn drop(&mut self) {
        // No shared objects. Releasing this context frees all resources allocated below.
        unsafe {
            CGLReleaseContext(self.0);
        }
    }
}
impl Drop for Current {
    fn drop(&mut self) {
        unsafe {
            CGLSetCurrentContext(self.0);
            if !self.0.is_null() {
                CGLReleaseContext(self.0);
            }
        }
    }
}
impl ContextHandle {
    fn new() -> Result<Self> {
        unsafe {
            // kCGLPFAOpenGLProfile, kCGLOGLPVersion_GL4_Core, kCGLPFAAllowOfflineRenderers.
            let attrs = [99, 0x4100, 96, 0];
            let mut format = ptr::null_mut();
            let mut count = 0;
            let mut context = ptr::null_mut();
            ensure!(
                CGLChoosePixelFormat(attrs.as_ptr(), &mut format, &mut count) == 0
                    && !format.is_null(),
                "No suitable OpenGL 4.1 pixel format"
            );
            let code = CGLCreateContext(format, ptr::null_mut(), &mut context);
            CGLReleasePixelFormat(format);
            ensure!(
                code == 0 && !context.is_null(),
                "Could not create an OpenGL 4.1 context ({code})"
            );
            Ok(Self(context))
        }
    }
    fn enter(&self) -> Result<Current> {
        unsafe {
            let prev = CGLGetCurrentContext();
            if !prev.is_null() {
                CGLRetainContext(prev);
            }
            let restore = Current(prev);
            ensure!(
                CGLSetCurrentContext(self.0) == 0,
                "Could not make the OpenGL context current"
            );
            Ok(restore)
        }
    }
}

struct Item {
    program: gl::Program,
    vao: gl::VertexArray,
    ubo: gl::Buffer,
    textures: Vec<(u32, gl::Texture)>,
}
pub(crate) struct GlScene {
    target: Surface,
    resolve: Option<Fullscreen>,
    filters: Vec<Fullscreen>,
    pub name: String,
    context: ContextHandle,
    gl: gl::Context,
    scene: Scene,
    items: Vec<Item>,
}
fn check(gl: &gl::Context) -> Result<()> {
    let code = unsafe { gl.get_error() };
    ensure!(code == gl::NO_ERROR, "OpenGL error 0x{code:04x}");
    Ok(())
}

unsafe fn load_gl() -> gl::Context {
    unsafe {
        gl::Context::from_loader_function(|name| {
            let symbol = CString::new(name).unwrap();
            dlsym(-2isize as Handle, symbol.as_ptr())
        })
    }
}
fn texture(
    gl: &gl::Context,
    width: u32,
    height: u32,
    data: Option<&[u8]>,
    depth: bool,
) -> Result<gl::Texture> {
    unsafe {
        let limit = gl.get_parameter_i32(gl::MAX_TEXTURE_SIZE) as u32;
        ensure!(
            width.max(height) <= limit,
            "OpenGL texture limit is {limit}, requested {width}×{height}"
        );
        let tex = gl.create_texture().map_err(anyhow::Error::msg)?;
        gl.bind_texture(gl::TEXTURE_2D, Some(tex));
        let (internal, format, kind) = if depth {
            (gl::DEPTH_COMPONENT32F, gl::DEPTH_COMPONENT, gl::FLOAT)
        } else {
            (gl::RGBA8, gl::RGBA, gl::UNSIGNED_BYTE)
        };
        gl.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            internal as i32,
            width as i32,
            height as i32,
            0,
            format,
            kind,
            gl::PixelUnpackData::Slice(data),
        );
        for p in [gl::TEXTURE_MIN_FILTER, gl::TEXTURE_MAG_FILTER] {
            gl.tex_parameter_i32(gl::TEXTURE_2D, p, gl::NEAREST as i32);
        }
        Ok(tex)
    }
}

fn link(gl: &gl::Context, vertex: &str, fragment: &str) -> Result<gl::Program> {
    unsafe {
        let program = gl.create_program().map_err(anyhow::Error::msg)?;
        let mut samplers = vec![];
        for (src, stage, kind) in [
            (vertex, ShaderStage::Vertex, gl::VERTEX_SHADER),
            (fragment, ShaderStage::Fragment, gl::FRAGMENT_SHADER),
        ] {
            let code = translate_shader(src, stage, &[Target::OpenGL])?
                .pop()
                .unwrap();
            let shader = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
            gl.shader_source(shader, std::str::from_utf8(&code.bytes)?);
            gl.compile_shader(shader);
            ensure!(
                gl.get_shader_compile_status(shader),
                "GLSL compilation failed. {}",
                gl.get_shader_info_log(shader)
            );
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
            samplers.extend(code.gl_samplers);
        }
        gl.link_program(program);
        ensure!(
            gl.get_program_link_status(program),
            "GLSL linking failed. {}",
            gl.get_program_info_log(program)
        );
        gl.use_program(Some(program));
        let blocks = gl.get_program_parameter_i32(program, gl::ACTIVE_UNIFORM_BLOCKS);
        for b in 0..blocks as u32 {
            gl.uniform_block_binding(program, b, 0);
        }
        for (binding, name) in samplers {
            let loc = gl.get_uniform_location(program, &name);
            gl.uniform_1_i32(loc.as_ref(), binding as i32);
        }
        check(gl)?;
        Ok(program)
    }
}

// Every resource is owned by the job's private CGL context. A pass keeps its
// input textures and output attachment in that same context across frames.
struct Surface {
    fbo: gl::Framebuffer,
    color: gl::Texture,
    depth: Option<gl::Texture>,
    size: [u32; 2],
}
impl Surface {
    fn new(gl: &gl::Context, [w, h]: [u32; 2], with_depth: bool) -> Result<Self> {
        unsafe {
            let mut viewport = [0; 2];
            gl.get_parameter_i32_slice(gl::MAX_VIEWPORT_DIMS, &mut viewport);
            ensure!(
                w <= viewport[0] as u32 && h <= viewport[1] as u32,
                "OpenGL viewport limit is {}×{}, requested {w}×{h}",
                viewport[0],
                viewport[1]
            );
            let color = texture(gl, w, h, None, false)?;
            let depth = with_depth
                .then(|| texture(gl, w, h, None, true))
                .transpose()?;
            let fbo = gl.create_framebuffer().map_err(anyhow::Error::msg)?;
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                Some(color),
                0,
            );
            if let Some(z) = depth {
                gl.framebuffer_texture_2d(
                    gl::FRAMEBUFFER,
                    gl::DEPTH_ATTACHMENT,
                    gl::TEXTURE_2D,
                    Some(z),
                    0,
                );
            }
            gl.bind_texture(gl::TEXTURE_2D, None);
            ensure!(
                gl.check_framebuffer_status(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE,
                "Incomplete OpenGL framebuffer"
            );
            check(gl)?;
            Ok(Self {
                fbo,
                color,
                depth,
                size: [w, h],
            })
        }
    }
    fn bind(&self, gl: &gl::Context) {
        unsafe {
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(self.fbo));
            gl.viewport(0, 0, self.size[0] as i32, self.size[1] as i32);
        }
    }
    fn read(&self, gl: &gl::Context) -> Result<RgbaImage> {
        let [w, h] = self.size;
        let mut pixels = RgbaImage::new(w, h);
        self.bind(gl);
        // The generated shader already fixes clip Y. Row zero is the top.
        unsafe {
            gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                gl::PixelPackData::Slice(Some(pixels.as_mut())),
            );
        }
        check(gl)?;
        Ok(pixels)
    }
}

struct Fullscreen {
    program: gl::Program,
    vao: gl::VertexArray,
    inputs: Vec<(u32, gl::Texture)>,
    output: Surface,
}
impl Fullscreen {
    fn new(
        gl: &gl::Context,
        source: &str,
        inputs: Vec<(u32, gl::Texture)>,
        size: [u32; 2],
        depth: bool,
    ) -> Result<Self> {
        let program = link(gl, shader::FULLSCREEN, source)?;
        let vao = unsafe { gl.create_vertex_array().map_err(anyhow::Error::msg)? };
        let output = Surface::new(gl, size, depth)?;
        Ok(Self {
            program,
            vao,
            inputs,
            output,
        })
    }
    fn filter(gl: &gl::Context, picture: &Picture, previous: &Surface) -> Result<Self> {
        let [w, h] = previous.size;
        let source = picture.fragment(Some(&[(w, h)]));
        let slot = picture.slots[0] as u32;
        Self::new(
            gl,
            &source,
            vec![(slot, previous.color)],
            picture.size(),
            false,
        )
    }
    fn draw(&self, gl: &gl::Context) {
        self.output.bind(gl);
        unsafe {
            gl.disable(gl::DITHER);
            gl.disable(gl::BLEND);
            if self.output.depth.is_some() {
                gl.enable(gl::DEPTH_TEST);
                gl.depth_func(gl::ALWAYS);
                gl.depth_mask(true);
            } else {
                gl.disable(gl::DEPTH_TEST);
            }
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            for &(slot, tex) in &self.inputs {
                gl.active_texture(gl::TEXTURE0 + slot);
                gl.bind_texture(gl::TEXTURE_2D, Some(tex));
            }
            gl.draw_arrays(gl::TRIANGLES, 0, 3);
        }
    }
}

pub(crate) struct GlPicture {
    context: ContextHandle,
    gl: gl::Context,
    base: Fullscreen,
    sizes: Vec<(u32, u32)>,
    filters: Vec<Fullscreen>,
    pub report: Report,
    pub verified_error: Option<u8>,
}
impl GlPicture {
    pub fn new(picture: &Picture, images: &[RgbaImage], opt: &Options) -> Result<Self> {
        let context = ContextHandle::new()?;
        let _guard = context.enter()?;
        let gl = unsafe { load_gl() };
        let mut inputs = Vec::new();
        for (&slot, img) in picture.slots.iter().zip(images) {
            inputs.push((
                slot as u32,
                texture(&gl, img.width(), img.height(), Some(img.as_raw()), false)?,
            ));
        }
        let sizes: Vec<_> = images.iter().map(RgbaImage::dimensions).collect();
        let sized = !sizes.is_empty() && opt.tune != Tune::Baseline;
        let source = picture.fragment(sized.then_some(&sizes));
        let base = Fullscreen::new(&gl, &source, inputs, picture.size(), false)?;
        let report = Report {
            kind: "render",
            source: "static",
            selected: if sized { "sized" } else { "generic" }.into(),
            baseline: "generic".into(),
            trials: vec![],
            rejected: vec![],
        };
        let mut job = Self {
            context,
            gl,
            base,
            sizes,
            filters: Vec::new(),
            report,
            verified_error: None,
        };
        if opt.verify {
            let error = crate::render::max_error(&job.run()?, &picture.render_cpu(images)?)?;
            ensure!(
                error <= 2,
                "OpenGL rendering exceeded the 2/255 tolerance ({error}/255)"
            );
            job.verified_error = Some(error);
        }
        Ok(job)
    }
    pub fn upload(&mut self, images: &[RgbaImage]) -> Result<()> {
        ensure!(
            self.sizes
                .iter()
                .copied()
                .eq(images.iter().map(RgbaImage::dimensions)),
            "Image count or dimensions changed"
        );
        let _guard = self.context.enter()?;
        for (img, &(_, texture)) in images.iter().zip(&self.base.inputs) {
            unsafe {
                self.gl.bind_texture(gl::TEXTURE_2D, Some(texture));
                self.gl.tex_sub_image_2d(
                    gl::TEXTURE_2D,
                    0,
                    0,
                    0,
                    img.width() as i32,
                    img.height() as i32,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    gl::PixelUnpackData::Slice(Some(img.as_raw())),
                );
            }
        }
        check(&self.gl)
    }
    pub fn append(&mut self, picture: &Picture) -> Result<()> {
        let _guard = self.context.enter()?;
        let output = &self.filters.last().unwrap_or(&self.base).output;
        self.filters
            .push(Fullscreen::filter(&self.gl, picture, output)?);
        Ok(())
    }
    fn draw(&self) {
        self.base.draw(&self.gl);
        for pass in &self.filters {
            pass.draw(&self.gl);
        }
    }
    pub fn benchmark(&self, samples: usize) -> Result<Timing> {
        let _guard = self.context.enter()?;
        measure_passes(&self.gl, samples, || self.draw())
    }
    pub fn run(&self) -> Result<RgbaImage> {
        let _guard = self.context.enter()?;
        self.draw();
        self.filters
            .last()
            .unwrap_or(&self.base)
            .output
            .read(&self.gl)
    }
}

impl GlScene {
    pub fn device_info() -> Result<(String, u32)> {
        let context = ContextHandle::new()?;
        let _guard = context.enter()?;
        unsafe {
            let gl = load_gl();
            let name = format!(
                "OpenGL {} {}",
                gl.get_parameter_string(gl::RENDERER),
                gl.get_parameter_string(gl::VERSION)
            );
            let mut viewport = [0; 2];
            gl.get_parameter_i32_slice(gl::MAX_VIEWPORT_DIMS, &mut viewport);
            let limit = gl
                .get_parameter_i32(gl::MAX_TEXTURE_SIZE)
                .min(viewport[0])
                .min(viewport[1]);
            ensure!(limit > 0, "OpenGL reported an invalid surface limit");
            Ok((name, limit as u32))
        }
    }
    pub(super) fn new(scene: &Scene, shaders: &shader::Shaders) -> Result<Self> {
        let context = ContextHandle::new()?;
        let _guard = context.enter()?;
        // SAFETY: all GL calls use the current private context, never shared between
        // threads. Its VAOs refer to validated, immutable vertex and index buffers.
        unsafe {
            let gl = load_gl();
            let name = gl.get_parameter_string(gl::RENDERER);
            let target = Surface::new(&gl, scene.raster_size(), true)?;
            let resolve = if scene.grid > 1 {
                Some(Fullscreen::new(
                    &gl,
                    &shader::resolve_shader(scene.grid, true),
                    vec![(0, target.color), (1, target.depth.unwrap())],
                    scene.size(),
                    true,
                )?)
            } else {
                None
            };
            gl.disable(gl::DITHER);
            gl.disable(gl::CULL_FACE);
            gl.blend_func_separate(
                gl::SRC_ALPHA,
                gl::ONE_MINUS_SRC_ALPHA,
                gl::ONE,
                gl::ONE_MINUS_SRC_ALPHA,
            );
            let [x, y, z, w] = scene.clear.to_array();
            gl.clear_color(x, y, z, w);
            check(&gl)?;

            let mut programs = vec![];
            for pair in &shaders.pairs {
                let program = link(&gl, &pair.vertex, &pair.fragment)?;
                programs.push(program);
            }
            let buffer = |target, data: &[u8]| -> Result<_> {
                let b = gl.create_buffer().map_err(anyhow::Error::msg)?;
                gl.bind_buffer(target, Some(b));
                gl.buffer_data_u8_slice(target, data, gl::STATIC_DRAW);
                Ok(b)
            };
            let mut images = HashMap::new();
            let mut meshes = HashMap::new();
            let mut items = vec![];
            for (d, &id) in scene.draws.iter().zip(&shaders.ids) {
                let mesh = &d.part.mesh;
                let key = Arc::as_ptr(mesh);
                let vao = if let Some(&vao) = meshes.get(&key) {
                    vao
                } else {
                    let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
                    gl.bind_vertex_array(Some(vao));
                    buffer(gl::ARRAY_BUFFER, bytemuck::cast_slice(&mesh.vertices))?;
                    buffer(
                        gl::ELEMENT_ARRAY_BUFFER,
                        bytemuck::cast_slice(&mesh.indices),
                    )?;
                    for (at, n, offset) in
                        [(0, 3, 0), (1, 3, 12), (2, 2, 24), (3, 4, 32), (4, 4, 48)]
                    {
                        gl.enable_vertex_attrib_array(at);
                        gl.vertex_attrib_pointer_f32(at, n, gl::FLOAT, false, 64, offset);
                    }
                    meshes.insert(key, vao);
                    vao
                };
                let mut textures = vec![];
                for (i, &used) in shaders.pairs[id].maps.iter().enumerate() {
                    if !used {
                        continue;
                    }
                    let img = d.part.material.maps[i].as_ref().unwrap();
                    let key = Arc::as_ptr(img);
                    let tex = if let Some(&t) = images.get(&key) {
                        t
                    } else {
                        let t = texture(&gl, img.width(), img.height(), Some(img.as_raw()), false)?;
                        images.insert(key, t);
                        t
                    };
                    textures.push((i as u32 + 1, tex));
                }
                let ubo = buffer(gl::UNIFORM_BUFFER, bytemuck::cast_slice(&scene.uniforms(d)))?;
                items.push((
                    d.slot,
                    Item {
                        program: programs[id],
                        vao,
                        ubo,
                        textures,
                    },
                ));
            }
            items.sort_unstable_by_key(|(id, _)| *id);
            let items = items.into_iter().map(|(_, v)| v).collect();
            check(&gl)?;
            Ok(Self {
                name,
                gl,
                context,
                scene: scene.clone(),
                target,
                resolve,
                filters: Vec::new(),
                items,
            })
        }
    }

    fn update(&self) -> Result<()> {
        let _guard = self.context.enter()?;
        let gl = &self.gl;
        unsafe {
            for d in &self.scene.draws {
                gl.bind_buffer(gl::UNIFORM_BUFFER, Some(self.items[d.slot].ubo));
                gl.buffer_sub_data_u8_slice(
                    gl::UNIFORM_BUFFER,
                    0,
                    bytemuck::cast_slice(&self.scene.uniforms(d)),
                );
            }
        }
        check(gl)
    }
    pub fn set_time(&mut self, seconds: f32) -> Result<()> {
        self.scene.set_time(seconds)?;
        self.update()
    }
    pub fn set_camera(&mut self, eye: [f32; 3], target: [f32; 3]) -> Result<()> {
        self.scene.set_camera(eye, target)?;
        self.update()
    }

    // Caller has bound this session's private context.
    unsafe fn draw(&self) {
        let gl = &self.gl;
        unsafe {
            self.target.bind(gl);
            if self.scene.depth {
                gl.enable(gl::DEPTH_TEST);
                gl.depth_func(gl::LESS);
            } else {
                gl.disable(gl::DEPTH_TEST);
            }
            gl.depth_mask(true);
            gl.clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            for d in &self.scene.draws {
                let item = &self.items[d.slot];
                gl.use_program(Some(item.program));
                gl.bind_vertex_array(Some(item.vao));
                gl.bind_buffer_base(gl::UNIFORM_BUFFER, 0, Some(item.ubo));
                for &(slot, tex) in &item.textures {
                    gl.active_texture(gl::TEXTURE0 + slot);
                    gl.bind_texture(gl::TEXTURE_2D, Some(tex));
                }
                if d.part.material.blend {
                    gl.enable(gl::BLEND);
                } else {
                    gl.disable(gl::BLEND);
                }
                gl.depth_mask(self.scene.depth && d.write_depth);
                gl.draw_elements(
                    gl::TRIANGLES,
                    d.part.mesh.indices.len() as i32,
                    gl::UNSIGNED_INT,
                    0,
                );
            }
        }

        if let Some(resolve) = &self.resolve {
            resolve.draw(gl);
        }
        for pass in &self.filters {
            pass.draw(gl);
        }
    }
    fn output(&self) -> &Surface {
        self.filters
            .last()
            .or(self.resolve.as_ref())
            .map_or(&self.target, |p| &p.output)
    }
    pub fn append(&mut self, picture: &Picture) -> Result<()> {
        let _guard = self.context.enter()?;
        let pass = Fullscreen::filter(&self.gl, picture, self.output())?;
        self.filters.push(pass);
        Ok(())
    }
    pub fn run_color(&self) -> Result<RgbaImage> {
        let _guard = self.context.enter()?;
        unsafe {
            self.draw();
        }
        self.output().read(&self.gl)
    }
    pub fn run(&self) -> Result<Frame> {
        let _guard = self.context.enter()?;
        let [w, h] = self.scene.size();
        let color = self.run_color()?;
        let mut depth = vec![1f32; (w * h) as usize];
        unsafe {
            self.gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                gl::DEPTH_COMPONENT,
                gl::FLOAT,
                gl::PixelPackData::Slice(Some(bytemuck::cast_slice_mut(&mut depth))),
            );
        }
        check(&self.gl)?;
        Ok(Frame { color, depth })
    }
    pub fn measure(&self) -> Result<f64> {
        let _guard = self.context.enter()?;
        let start = Instant::now();
        unsafe {
            self.draw();
            self.gl.finish();
        }
        let us = start.elapsed().as_secs_f64() * 1e6;
        check(&self.gl)?;
        Ok(us)
    }
    pub fn benchmark(&self, samples: usize) -> Result<Timing> {
        let _guard = self.context.enter()?;
        measure_passes(&self.gl, samples, || unsafe { self.draw() })
    }
}
fn measure_passes(gl: &gl::Context, samples: usize, draw: impl Fn()) -> Result<Timing> {
    ensure!(
        (3..=101).contains(&samples),
        "Drawing requires 3 to 101 timing samples"
    );
    let mut times = Vec::with_capacity(samples);
    for i in 0..samples + 3 {
        let start = Instant::now();
        draw();
        unsafe {
            gl.finish();
        }
        if i >= 3 {
            times.push(start.elapsed().as_secs_f64() * 1e6);
        }
    }
    check(gl)?;
    Timing::summarize(times, 1)
}
