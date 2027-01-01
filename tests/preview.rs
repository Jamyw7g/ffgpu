#![cfg(feature = "native")]
use anyhow::{Result, ensure};
use ffgpu::render::{RgbaImage, load_image, max_error};
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "build the preview using scripts/preview.mjs, requires Dawn"]
fn packaged_shaders_match_png() -> Result<()> {
    let dir = Path::new("target/preview");
    let src = load_image(&dir.join("sunset/reference.png"))?;
    fs::write(dir.join("sunset/input.rgba"), src.as_raw())?;
    ensure!(
        Command::new("node")
            .arg("tests/preview.mjs")
            .status()?
            .success(),
        "preview bundle failed"
    );
    for id in ["sunset", "lens", "poster", "mono", "ink", "portrait"] {
        let expected = load_image(&dir.join(id).join("reference.png"))?;
        let data = fs::read(dir.join(id).join("webgpu.rgba"))?;
        let got = RgbaImage::from_raw(src.width(), src.height(), data).unwrap();
        let delta = max_error(&expected, &got)?;
        println!("{id} max={delta}");
        ensure!(delta <= 2, "unexpected pixel difference in {id}");
    }
    Ok(())
}
