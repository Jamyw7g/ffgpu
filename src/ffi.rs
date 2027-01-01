//! Shared C ABI helpers. Compiler-only builds export just the compiler and error API.
use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
};

#[repr(C)]
pub struct FFInput {
    name: *const c_char,
    dims: *const u32,
    rank: usize,
    data: *const f32,
    count: usize,
}

thread_local! {
    static ERROR:RefCell<CString>=RefCell::new(CString::default());
}

fn attempt<T>(fallback: T, call: impl FnOnce() -> Result<T>) -> T {
    let message = match catch_unwind(AssertUnwindSafe(call)) {
        Ok(Ok(v)) => return v,
        Ok(Err(e)) => format!("{e:#}"),
        Err(_) => "FFGPU internal error".to_owned(),
    };
    ERROR.with(|s| s.replace(CString::new(message.replace('\0', "?")).unwrap()));
    fallback
}

#[unsafe(no_mangle)]
pub extern "C" fn ffgpu_error() -> *const c_char {
    ERROR.with(|s| s.borrow().as_ptr())
}

// All foreign slices are borrowed only for the duration of a call. The caller
// supplies live, initialized, correctly aligned regions of the declared lengths.
unsafe fn view<'a, T>(p: *const T, n: usize) -> Result<&'a [T]> {
    if n == 0 {
        return Ok(&[]);
    }
    ensure!(
        !p.is_null() && p.is_aligned() && n <= isize::MAX as usize / std::mem::size_of::<T>(),
        "invalid buffer"
    );
    Ok(unsafe { slice::from_raw_parts(p, n) })
}
unsafe fn string<'a>(p: *const c_char) -> Result<&'a str> {
    ensure!(!p.is_null(), "null string");
    Ok(unsafe { CStr::from_ptr(p) }.to_str()?)
}

macro_rules! release {
    ($name:ident,$ty:ty) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(p: *mut $ty) {
            if !p.is_null() {
                drop(unsafe { Box::from_raw(p) });
            }
        }
    };
}

#[cfg(feature = "native")]
mod compat;
mod compiler;
#[cfg(feature = "native")]
mod unified;
