//! A small byte-oriented ABI for the browser compiler. No JavaScript evaluator,
//! filesystem, WebGPU adapter or WASI imports. The JS side owns a copy of the
//! returned package before making another call.
use crate::{AssetMap, Compiler, Export, Kind, Shape, targets};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    source: String,
    target: String,
    cpp: Option<String>,
    kind: Option<Kind>,
    size: Option<[u32; 2]>,
    aa: Option<u32>,
    time: Option<f32>,
    #[serde(default)]
    auto_tune: bool,
    variants: Option<bool>,
    #[serde(default)]
    shapes: BTreeMap<String, Vec<u32>>,
    #[serde(default)]
    vectors: BTreeMap<String, usize>,
    assets: Vec<(PathBuf, usize)>,
}

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn ffgpu_input(size: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|buf| {
        buf.clear();
        if size > 512 * 1024 * 1024 || buf.try_reserve(size).is_err() {
            return std::ptr::null_mut();
        }
        buf.resize(size, 0);
        buf.as_mut_ptr()
    })
}

// A little-endian u32 header length, UTF-8 JSON, then binary assets in
// declaration order. No base64 or per-byte JS calls for large meshes.
fn process(buf: &mut Vec<u8>) -> Result<()> {
    let mut bytes = buf.as_slice();
    let len = bytes.split_off(..4).context("Missing input header")?;
    let header = bytes
        .split_off(..u32::from_le_bytes(len.try_into()?) as usize)
        .context("Invalid input header")?;
    let req: Request = serde_json::from_slice(header)?;
    let mut assets = AssetMap::new();
    for (name, size) in req.assets {
        let data = bytes.split_off(..size).context("Truncated input asset")?;
        ensure!(
            assets.insert(name, data.to_vec()).is_none(),
            "Duplicate input asset"
        );
    }
    ensure!(bytes.is_empty(), "Unexpected trailing input data");
    let mut compiler = Compiler {
        kind: req.kind,
        size: req.size,
        samples_per_pixel: req.aa,
        time: req.time,
        shapes: req
            .shapes
            .into_iter()
            .map(|(k, v)| Ok((k, Shape::new(v)?)))
            .collect::<Result<_>>()?,
    };
    compiler.infer_vectors(
        &req.source,
        req.vectors.iter().map(|(k, v)| (k.as_str(), *v)),
    )?;
    let program = compiler.compile_with_assets(&req.source, &assets)?;
    drop(assets);
    let package = Export {
        targets: &targets(&req.target)?,
        variants: req
            .variants
            .unwrap_or(req.auto_tune && program.kind() != Kind::Render),
        cpp: req.cpp.as_deref(),
        dxc: None,
    }
    .emit(&program)?;
    let names = package
        .files
        .iter()
        .map(|(name, data)| (name, data.len()))
        .collect::<Vec<_>>();
    let index = serde_json::to_vec(&names)?;
    buf.clear();
    buf.extend_from_slice(&(index.len() as u32).to_le_bytes());
    buf.extend_from_slice(&index);
    for bytes in package.files.into_values() {
        buf.extend_from_slice(&bytes);
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn ffgpu_translate() -> *const u8 {
    BUFFER.with_borrow_mut(|buf| {
        if let Err(error) = process(buf) {
            buf.clear();
            buf.extend_from_slice(&0_u32.to_le_bytes());
            buf.extend_from_slice(format!("{error:#}").as_bytes());
        }
        buf.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn ffgpu_length() -> usize {
    BUFFER.with_borrow(Vec::len)
}
