//! A thin ABI over the same Runtime as the CLI.
use super::{FFInput, attempt, compiler::input_shapes, string, view};
use crate::{
    Data, Device, Executable, Inputs, Output, Program, Runtime,
    render::{self, RgbaImage},
};
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use std::{
    ffi::{CString, c_char, c_int},
    ptr,
};

#[repr(C)]
pub struct FFImage {
    width: u32,
    height: u32,
    data: *const u8,
    bytes: usize,
}

pub(super) unsafe fn copy_images(images: *const FFImage, count: usize) -> Result<Vec<RgbaImage>> {
    ensure!(count <= 2, "at most two images");
    unsafe { view(images, count) }?
        .iter()
        .map(|img| {
            let (w, h) = (img.width, img.height);
            ensure!(
                (1..=render::MAX_DIMENSION).contains(&w)
                    && (1..=render::MAX_DIMENSION).contains(&h)
                    && img.bytes == (w * h * 4) as usize,
                "invalid RGBA8 image size"
            );
            let data = unsafe { view(img.data, img.bytes) }?.to_vec();
            RgbaImage::from_raw(w, h, data).context("invalid RGBA8 image")
        })
        .collect()
}

#[repr(C)]
#[derive(Default)]
pub struct FFOutput {
    kind: u32,
    width: u32,
    height: u32,
    dims: *const u32,
    rank: usize,
    values: *const f32,
    count: usize,
    rgba: *const u8,
    depth: *const f32,
}

pub struct FFRuntime {
    inner: Runtime,
    label: CString,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_runtime_create(name: *const c_char) -> *mut FFRuntime {
    attempt(ptr::null_mut(), || {
        let device =
            Device::from_str(unsafe { string(name) }?, true).map_err(anyhow::Error::msg)?;
        let inner = Runtime::open(device)?;
        let label = CString::new(inner.device())?;
        Ok(Box::into_raw(Box::new(FFRuntime { inner, label })))
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_runtime_device(runtime: *const FFRuntime) -> *const c_char {
    unsafe { runtime.as_ref() }.map_or(ptr::null(), |r| r.label.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_prepare(
    runtime: *const FFRuntime,
    module: *const Program,
    tensors: *const FFInput,
    count: usize,
    images: *const FFImage,
    image_count: usize,
) -> *mut Executable {
    attempt(ptr::null_mut(), || {
        let rt = unsafe { runtime.as_ref() }.context("Null runtime")?;
        let program = unsafe { module.as_ref() }.context("Null module")?;
        let inputs = if count != 0 {
            ensure!(image_count == 0, "Use tensors or images in one call");
            let Program::Compute(graph) = program else {
                bail!("Expected a compute program")
            };
            let tensors = unsafe { view(tensors, count) }?;
            let shapes = unsafe { input_shapes(tensors) }?;
            ensure!(
                shapes == graph.inputs(),
                "Tensor names or shapes do not match the program"
            );
            let mut data = Data::new();
            for t in tensors {
                let name = unsafe { string(t.name) }?;
                ensure!(
                    t.count == shapes[name].size() as usize,
                    "Wrong input count for {name}"
                );
                data.insert(name.to_owned(), unsafe { view(t.data, t.count) }?.to_vec());
            }
            Inputs::Tensors(data)
        } else if image_count != 0 {
            Inputs::Images(unsafe { copy_images(images, image_count) }?)
        } else {
            Inputs::None
        };
        let job = rt.inner.prepare(program, inputs)?;
        Ok(Box::into_raw(Box::new(job)))
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_write(
    job: *mut Executable,
    name: *const c_char,
    data: *const f32,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let job = unsafe { job.as_mut() }.context("Null job")?;
        job.write(unsafe { string(name) }?, unsafe { view(data, count) }?)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_upload(
    job: *mut Executable,
    images: *const FFImage,
    count: usize,
) -> c_int {
    attempt(-1, || {
        let job = unsafe { job.as_mut() }.context("Null job")?;
        job.upload(unsafe { copy_images(images, count) }?)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_filter(job: *mut Executable, source: *const c_char) -> c_int {
    attempt(-1, || {
        let job = unsafe { job.as_mut() }.context("Null job")?;
        job.filter(unsafe { string(source) }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_then(job: *mut Executable, module: *const Program) -> c_int {
    attempt(-1, || {
        let job = unsafe { job.as_mut() }.context("Null job")?;
        job.then(unsafe { module.as_ref() }.context("Null module")?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_set_time(job: *mut Executable, seconds: f32) -> c_int {
    attempt(-1, || {
        unsafe { job.as_mut() }
            .context("Null job")?
            .set_time(seconds)?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_set_camera(
    job: *mut Executable,
    eye: *const f32,
    target: *const f32,
) -> c_int {
    attempt(-1, || {
        let job = unsafe { job.as_mut() }.context("Null job")?;
        job.set_camera(
            unsafe { view(eye, 3) }?.try_into()?,
            unsafe { view(target, 3) }?.try_into()?,
        )?;
        Ok(0)
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_job_run(job: *mut Executable, out: *mut FFOutput) -> *mut Output {
    attempt(ptr::null_mut(), || {
        let view = unsafe { out.as_mut() }.context("Null output view")?;
        *view = FFOutput::default();
        let job = unsafe { job.as_mut() }.context("Null job")?;
        let output = Box::new(job.run()?);
        match &*output {
            Output::Tensor { shape, values } => {
                view.kind = 1;
                view.dims = shape.dims().as_ptr();
                view.rank = shape.dims().len();
                view.values = values.as_ptr();
                view.count = values.len();
            }
            image => {
                let color = image.color()?;
                view.kind = 2;
                view.width = color.width();
                view.height = color.height();
                view.rgba = color.as_raw().as_ptr();
                if let Output::Scene(frame) = image {
                    view.kind = 3;
                    view.depth = frame.depth.as_ptr();
                }
            }
        }
        Ok(Box::into_raw(output))
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_result_save_png(
    result: *const Output,
    path: *const c_char,
) -> c_int {
    attempt(-1, || {
        unsafe { result.as_ref() }
            .context("Null result")?
            .save_png(unsafe { string(path) }?)?;
        Ok(0)
    })
}

release!(ffgpu_runtime_free, FFRuntime);
release!(ffgpu_job_free, Executable);
release!(ffgpu_result_free, Output);
