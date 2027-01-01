//! Legacy fixed-kind handles reuse the unified preparation and execution paths.
use super::{
    FFInput, attempt,
    compiler::input_shapes,
    string,
    unified::{FFImage, copy_images},
    view,
};
use crate::{
    Data, Device, Executable, Inputs, Output, Program, Runtime, Shape, compile,
    render::{self, Picture},
    scene::{Frame, Scene},
};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use std::{
    ffi::{CString, c_char, c_int},
    ptr,
    sync::Arc,
};

fn prepare(device: &str, program: Program, inputs: Inputs) -> Result<(Executable, CString)> {
    let device = Device::from_str(device, true).map_err(anyhow::Error::msg)?;
    let runtime = Runtime::open(device)?;
    let job = runtime.prepare(&program, inputs)?;
    Ok((job, CString::new(runtime.device())?))
}
pub struct FFProgram {
    shape: Shape,
    job: Executable,
    device: CString,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_create(
    source: *const c_char,
    inputs: *const FFInput,
    n: usize,
    device: *const c_char,
) -> *mut FFProgram {
    attempt(ptr::null_mut(), || {
        let source = unsafe { string(source) }?;
        let device = unsafe { string(device) }?;
        let inputs = unsafe { view(inputs, n) }?;
        let shapes = unsafe { input_shapes(inputs) }?;
        let mut data = Data::new();
        for input in inputs {
            let name = unsafe { string(input.name) }?;
            ensure!(
                shapes[name].size() as usize == input.count,
                "Input size mismatch: {name}"
            );
            data.insert(
                name.into(),
                unsafe { view(input.data, input.count) }?.to_vec(),
            );
        }
        let graph = compile(source, &shapes)?;
        ensure!(graph.inputs() == shapes, "Unused input");
        let shape = graph.output_shape().clone();
        let (job, device) = prepare(
            device,
            Program::Compute(Arc::new(graph)),
            Inputs::Tensors(data),
        )?;
        Ok(Box::into_raw(Box::new(FFProgram { shape, job, device })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_write(
    program: *mut FFProgram,
    name: *const c_char,
    values: *const f32,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let p = unsafe { program.as_mut() }.context("null program")?;
        let name = unsafe { string(name) }?;
        let data = unsafe { view(values, count) }?;
        p.job.write(name, data)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_run(
    program: *mut FFProgram,
    output: *mut f32,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let p = unsafe { program.as_mut() }.context("null program")?;
        ensure!(
            !output.is_null() && output.is_aligned() && count == p.shape.size() as usize,
            "invalid output buffer"
        );
        let frame = p.job.run()?;
        let result = frame.values()?;
        ensure!(result.len() == count, "internal output size mismatch");
        unsafe { ptr::copy_nonoverlapping(result.as_ptr(), output, count) };
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_output_count(p: *const FFProgram) -> usize {
    unsafe { p.as_ref() }.map_or(0, |p| p.shape.size() as usize)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_shape(p: *const FFProgram, rank: *mut usize) -> *const u32 {
    let Some(p) = (unsafe { p.as_ref() }) else {
        return ptr::null();
    };
    let dims = p.shape.dims();
    if let Some(rank) = unsafe { rank.as_mut() } {
        *rank = dims.len();
    }
    dims.as_ptr()
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_device(p: *const FFProgram) -> *const c_char {
    unsafe { p.as_ref() }.map_or(ptr::null(), |p| p.device.as_ptr())
}
release!(ffgpu_free, FFProgram);

pub struct FFRenderer {
    size: [u32; 2],
    job: Executable,
    device: CString,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_renderer_create(
    source: *const c_char,
    width: u32,
    height: u32,
    images: *const FFImage,
    count: usize,
    device: *const c_char,
) -> *mut FFRenderer {
    attempt(ptr::null_mut(), || {
        let picture = Picture::compile(unsafe { string(source) }?, width, height)?;
        let images = unsafe { copy_images(images, count) }?;
        let (job, device) = prepare(
            unsafe { string(device) }?,
            Program::Render(Arc::new(picture)),
            Inputs::Images(images),
        )?;
        Ok(Box::into_raw(Box::new(FFRenderer {
            size: [width, height],
            job,
            device,
        })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_renderer_device(p: *const FFRenderer) -> *const c_char {
    unsafe { p.as_ref() }.map_or(ptr::null(), |p| p.device.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_renderer_write(
    p: *mut FFRenderer,
    images: *const FFImage,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let p = unsafe { p.as_mut() }.context("null renderer")?;
        let next = unsafe { copy_images(images, count) }?;
        p.job.upload(next)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_render(p: *mut FFRenderer, out: *mut u8, bytes: usize) -> c_int {
    attempt(-1, || {
        let p = unsafe { p.as_mut() }.context("null renderer")?;
        let [w, h] = p.size;
        ensure!(
            !out.is_null() && bytes == (w * h * 4) as usize,
            "invalid output buffer"
        );
        let result = p.job.run()?;
        let frame = result.color()?;
        unsafe { ptr::copy_nonoverlapping(frame.as_raw().as_ptr(), out, bytes) };
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_render_png(p: *mut FFRenderer, path: *const c_char) -> c_int {
    attempt(-1, || {
        let p = unsafe { p.as_mut() }.context("null renderer")?;
        let path = unsafe { string(path) }?;
        p.job.run()?.save_png(path)?;
        Ok(0)
    })
}

release!(ffgpu_renderer_free, FFRenderer);

pub struct FFScene {
    size: [u32; 2],
    job: Executable,
    device: CString,
}
impl FFScene {
    fn allocate(scene: Scene, device: &str) -> Result<*mut Self> {
        let size = scene.size();
        let (job, device) = prepare(device, Program::Scene(Arc::new(scene)), Inputs::None)?;
        Ok(Box::into_raw(Box::new(Self { size, job, device })))
    }
    fn frame(&mut self) -> Result<Frame> {
        let Output::Scene(frame) = self.job.run()? else {
            unreachable!()
        };
        Ok(frame)
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_create(
    source: *const c_char,
    root: *const c_char,
    width: u32,
    height: u32,
    device: *const c_char,
) -> *mut FFScene {
    attempt(ptr::null_mut(), || {
        let text = unsafe { string(source) }?;
        let path = if root.is_null() {
            "."
        } else {
            unsafe { string(root) }?
        };
        let scene = Scene::compile(text, std::path::Path::new(path), width, height)?;
        FFScene::allocate(scene, unsafe { string(device) }?)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_load(
    file: *const c_char,
    width: u32,
    height: u32,
    device: *const c_char,
) -> *mut FFScene {
    attempt(ptr::null_mut(), || {
        let scene = Scene::load(
            std::path::Path::new(unsafe { string(file) }?),
            width,
            height,
        )?;
        FFScene::allocate(scene, unsafe { string(device) }?)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_device(p: *const FFScene) -> *const c_char {
    unsafe { p.as_ref() }.map_or(ptr::null(), |p| p.device.as_ptr())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_set_time(p: *mut FFScene, seconds: f32) -> c_int {
    attempt(-1, || {
        let s = unsafe { p.as_mut() }.context("null scene")?;
        s.job.set_time(seconds)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_set_camera(
    p: *mut FFScene,
    eye: *const f32,
    target: *const f32,
) -> c_int {
    attempt(-1, || {
        let s = unsafe { p.as_mut() }.context("null scene")?;
        let eye = unsafe { view(eye, 3) }?.try_into()?;
        let target = unsafe { view(target, 3) }?.try_into()?;
        s.job.set_camera(eye, target)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_render(
    p: *mut FFScene,
    out: *mut u8,
    bytes: usize,
    depth: *mut f32,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let s = unsafe { p.as_mut() }.context("null scene")?;
        let pixels = (s.size[0] * s.size[1]) as usize;
        ensure!(
            !out.is_null() && bytes == pixels * 4,
            "invalid scene RGBA8 output"
        );
        ensure!(
            (depth.is_null() && count == 0)
                || (!depth.is_null() && depth.is_aligned() && count == pixels),
            "invalid scene depth output"
        );
        let frame = s.frame()?;
        unsafe {
            ptr::copy_nonoverlapping(frame.color.as_raw().as_ptr(), out, bytes);
            if count > 0 {
                ptr::copy_nonoverlapping(frame.depth.as_ptr(), depth, count);
            }
        }
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_scene_render_png(
    p: *mut FFScene,
    color_path: *const c_char,
    depth_path: *const c_char,
) -> c_int {
    attempt(-1, || {
        let s = unsafe { p.as_mut() }.context("null scene")?;
        let color = std::path::Path::new(unsafe { string(color_path) }?);
        let depth = if depth_path.is_null() {
            None
        } else {
            Some(std::path::Path::new(unsafe { string(depth_path) }?))
        };
        ensure!(depth != Some(color), "color and depth need separate files");
        let frame = s.frame()?;
        render::save_png(&frame.color, color)?;
        if let Some(path) = depth {
            render::save_png(&frame.depth_image(), path)?;
        }
        Ok(0)
    })
}
release!(ffgpu_scene_free, FFScene);
