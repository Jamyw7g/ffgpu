//! This ABI is usable without the native runtime.
use super::{FFInput, attempt, string, view};
use crate::{Compiler, Export, Kind, Program, Shape, Shapes, targets};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use std::{
    ffi::{CString, c_char, c_int},
    path::Path,
    ptr,
};

#[repr(C)]
pub struct FFSource {
    file: *const c_char,
    source: *const c_char,
    asset_root: *const c_char,
    kind: *const c_char,
    width: u32,
    height: u32,
    samples_per_pixel: u32,
    declarations: *const FFInput,
    count: usize,
}

pub(super) unsafe fn input_shapes(inputs: &[FFInput]) -> Result<Shapes> {
    let mut shapes = Shapes::new();
    for t in inputs {
        let name = unsafe { string(t.name) }?;
        ensure!(t.rank <= crate::ir::MAX_RANK, "Rank too large");
        let shape = Shape::new(unsafe { view(t.dims, t.rank) }?.to_vec())?;
        ensure!(
            shapes.insert(name.into(), shape).is_none(),
            "Duplicate tensor {name}"
        );
    }
    Ok(shapes)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_compile(desc: *const FFSource) -> *mut Program {
    attempt(ptr::null_mut(), || {
        let d = unsafe { desc.as_ref() }.context("Null source descriptor")?;
        ensure!(
            d.file.is_null() != d.source.is_null(),
            "Supply one file or inline source"
        );
        let kind = if d.kind.is_null() {
            None
        } else {
            Some(Kind::from_str(unsafe { string(d.kind) }?, true).map_err(anyhow::Error::msg)?)
        };
        let compiler = Compiler {
            kind,
            size: ((d.width, d.height) != (0, 0)).then_some([d.width, d.height]),
            samples_per_pixel: (d.samples_per_pixel != 0).then_some(d.samples_per_pixel),
            shapes: unsafe { input_shapes(view(d.declarations, d.count)?)? },
            ..Compiler::default()
        };
        let program = if d.file.is_null() {
            let root = if d.asset_root.is_null() {
                "."
            } else {
                unsafe { string(d.asset_root) }?
            };
            compiler.compile_at(unsafe { string(d.source) }?, Path::new(root))?
        } else {
            ensure!(
                d.asset_root.is_null(),
                "Files resolve assets relative to their own directory"
            );
            compiler.load(unsafe { string(d.file) }?)?
        };
        Ok(Box::into_raw(Box::new(program)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_export(
    module: *const Program,
    names: *const c_char,
    dir: *const c_char,
    variants: c_int,
    dxc: *const c_char,
) -> c_int {
    unsafe { ffgpu_export_cpp(module, names, dir, variants, dxc, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_export_cpp(
    module: *const Program,
    names: *const c_char,
    dir: *const c_char,
    variants: c_int,
    dxc: *const c_char,
    cpp: *const c_char,
) -> c_int {
    attempt(-1, || {
        let program = unsafe { module.as_ref() }.context("Null module")?;
        let targets = targets(unsafe { string(names) }?)?;
        let dxc = if dxc.is_null() {
            None
        } else {
            Some(Path::new(unsafe { string(dxc) }?))
        };
        let cpp = (!cpp.is_null())
            .then(|| unsafe { string(cpp) })
            .transpose()?;
        Export {
            targets: &targets,
            variants: variants != 0,
            dxc,
            cpp,
        }
        .write(program, unsafe { string(dir) }?)?;
        Ok(0)
    })
}

release!(ffgpu_module_free, Program);

/// A stable collection of borrowed views backed by the package.
pub struct FFPackage {
    files: Vec<(CString, Vec<u8>)>,
}

#[repr(C)]
#[derive(Default)]
pub struct FFFile {
    name: *const c_char,
    data: *const u8,
    size: usize,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_emit(
    module: *const Program,
    names: *const c_char,
    variants: c_int,
) -> *mut FFPackage {
    unsafe { ffgpu_emit_cpp(module, names, variants, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_emit_cpp(
    module: *const Program,
    names: *const c_char,
    variants: c_int,
    cpp: *const c_char,
) -> *mut FFPackage {
    attempt(ptr::null_mut(), || {
        let program = unsafe { module.as_ref() }.context("Null module")?;
        let targets = targets(unsafe { string(names) }?)?;
        let cpp = (!cpp.is_null())
            .then(|| unsafe { string(cpp) })
            .transpose()?;
        let package = Export {
            targets: &targets,
            variants: variants != 0,
            dxc: None,
            cpp,
        }
        .emit(program)?;
        let files = package
            .files
            .into_iter()
            .map(|(name, data)| Ok((CString::new(name)?, data)))
            .collect::<Result<_>>()?;
        Ok(Box::into_raw(Box::new(FFPackage { files })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_package_count(package: *const FFPackage) -> usize {
    unsafe { package.as_ref() }.map_or(0, |p| p.files.len())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ffgpu_package_file(
    package: *const FFPackage,
    index: usize,
    output: *mut FFFile,
) -> c_int {
    attempt(-1, || {
        let out = unsafe { output.as_mut() }.context("Null file view")?;
        *out = FFFile::default();
        let package = unsafe { package.as_ref() }.context("Null package")?;
        let (name, data) = package
            .files
            .get(index)
            .context("File index out of bounds")?;
        *out = FFFile {
            name: name.as_ptr(),
            data: data.as_ptr(),
            size: data.len(),
        };
        Ok(0)
    })
}
release!(ffgpu_package_free, FFPackage);
