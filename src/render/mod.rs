//! One expression per pixel, lowered to one full-screen render pass.
mod builtins;
mod cpu;
#[cfg(feature = "native")]
mod gpu;
mod shader;
#[cfg(feature = "native")]
mod tune;

pub(crate) use builtins::PixelEnv;
#[cfg(feature = "native")]
pub use gpu::RenderSession;
pub use image::RgbaImage;

use crate::{ir::*, parser};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

/// Portable single-texture ceiling. The active device may have a smaller limit.
pub const MAX_DIMENSION: u32 = 16_384;
pub(crate) const MAX_IMAGE_BYTES: u64 = 4 * MAX_DIMENSION as u64 * MAX_DIMENSION as u64;
const NAMES: [&str; 2] = ["image", "image2"];

pub(crate) fn sample_grid(samples: u32) -> Result<u32> {
    match samples {
        1 => Ok(1),
        4 => Ok(2),
        16 => Ok(4),
        _ => anyhow::bail!("Expected 1, 4 or 16 samples per pixel, got {samples}"),
    }
}

pub(crate) fn check_size(w: u32, h: u32) -> Result<()> {
    ensure!(
        (1..=MAX_DIMENSION).contains(&w) && (1..=MAX_DIMENSION).contains(&h),
        "Image dimensions must be between 1 and {MAX_DIMENSION}, got {w}×{h}"
    );
    Ok(())
}

/// Decode a still PNG, JPEG or WebP to top-down RGBA8, applying orientation metadata.
pub fn load_image(path: &Path) -> Result<RgbaImage> {
    decode_image(ImageReader::open(path)?.with_guessed_format()?)
}

pub(crate) fn decode_image<R: std::io::BufRead + std::io::Seek>(
    mut reader: ImageReader<R>,
) -> Result<RgbaImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    // Allow 16-bit RGBA sources within the same pixel bounds.
    limits.max_alloc = Some(MAX_IMAGE_BYTES * 2);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

pub fn save_png(image: &RgbaImage, path: &Path) -> Result<()> {
    check_size(image.width(), image.height())?;
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let parent = path.parent().context("Specify a PNG output path")?;
    fs::create_dir_all(parent)?;
    // Write beside the destination, so a failed encode cannot truncate an existing file.
    let temp = parent.join(format!(
        ".ffgpu-{}-{}.png.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let file = fs::File::create_new(&temp)
        .with_context(|| format!("Could not create {}", temp.display()))?;
    let write = || -> Result<()> {
        let mut out = BufWriter::new(file);
        image.write_to(&mut out, ImageFormat::Png)?;
        out.flush()?;
        drop(out);
        fs::rename(&temp, path)?;
        Ok(())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("Could not write PNG file {}", path.display()))
}

#[derive(Debug)]
pub struct Picture {
    graph: Graph,
    size: [u32; 2],
    grid: u32,
    // Live inputs in declaration order. Can be non-contiguous after DCE.
    pub(crate) slots: Vec<u8>,
}

impl Picture {
    pub fn compile(source: &str, width: u32, height: u32) -> Result<Self> {
        check_size(width, height)?;
        let size = [width, height];
        let graph = parser::compile_pixel(source, size)?;
        let mut slots = vec![];
        for (id, &live) in graph.live.iter().enumerate() {
            if live
                && let Op::Pixel(Pixel::Texel { slot, .. } | Pixel::Sample { slot, .. }) =
                    *graph.op(id)
                && !slots.contains(&slot)
            {
                slots.push(slot);
            }
        }
        slots.sort_unstable();
        Ok(Self {
            graph,
            size,
            slots,
            grid: 1,
        })
    }

    /// Evaluate at 1, 4 or 16 subpixel positions per pixel. Dimensions and
    /// pixel-space filter offsets stay in output pixels.
    pub fn set_aa(&mut self, samples: u32) -> Result<()> {
        self.grid = sample_grid(samples)?;
        Ok(())
    }

    pub fn samples_per_pixel(&self) -> u32 {
        self.grid * self.grid
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Supply exactly these images to render_cpu / prepare_render, in this order.
    pub fn inputs(&self) -> Vec<&'static str> {
        self.slots
            .iter()
            .map(|&slot| NAMES[slot as usize])
            .collect()
    }

    pub fn optimizations(&self) -> &Optimizations {
        self.graph.optimizations()
    }

    pub fn check_inputs(&self, images: &[RgbaImage]) -> Result<()> {
        ensure!(
            !self.slots.is_empty() || images.is_empty(),
            "The result does not use input images. Remove extra --input arguments"
        );
        ensure!(
            images.len() == self.slots.len(),
            "The program expects {} images ({}), got {}. Pass --input once per image",
            self.slots.len(),
            self.inputs().join(", "),
            images.len()
        );
        for image in images {
            check_size(image.width(), image.height())?;
        }
        Ok(())
    }
}

/// Largest absolute difference in encoded 8-bit channels, including alpha.
pub fn max_error(a: &RgbaImage, b: &RgbaImage) -> Result<u8> {
    ensure!(
        a.dimensions() == b.dimensions(),
        "Image dimensions do not match"
    );
    Ok(a.as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0))
}
