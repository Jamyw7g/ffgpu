//! A standalone viewer. Generating it needs neither Node nor an available graphics device.
use super::Language;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD, write::EncoderWriter};
use ffgpu::{
    Target,
    render::{Picture, RgbaImage},
    scene::Scene,
};
use flate2::{Compression, write::GzEncoder};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

const TEMPLATE: &str = include_str!("../examples/scene.html");
const INK: &str = include_str!("../examples/ink.ff");

fn png(image: &RgbaImage) -> Result<String> {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes).write_image(
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

fn exported_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(dir)?
        .map(|f| f.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    files.sort();
    Ok(files)
}

fn file_name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|f| f.to_str())
        .context("Expected a UTF-8 filename")
}

// Stream the exporter-owned resources into a gzip-compressed JSON object. Base64's
// alphabet needs no JSON escapes. Don't materialize the uncompressed archive.
fn archive(dir: &Path) -> Result<String> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(b"{")?;
    for (i, path) in exported_files(dir)?.iter().enumerate() {
        if i > 0 {
            gzip.write_all(b",")?;
        }
        serde_json::to_writer(&mut gzip, file_name(path)?)?;
        gzip.write_all(b":\"")?;
        // EncoderWriter can report zero consumed bytes when its delegate does a
        // short write. Buffer its 1 KiB output chunks before handing them to gzip.
        let mut text = EncoderWriter::new(BufWriter::new(&mut gzip), &STANDARD);
        io::copy(&mut File::open(path)?, &mut text)?;
        text.finish()?.flush()?;
        drop(text);
        gzip.write_all(b"\"")?;
    }
    gzip.write_all(b"}")?;
    Ok(STANDARD.encode(gzip.finish()?))
}

fn ink_program(effect: &Picture) -> Result<Value> {
    let dir = tempfile::tempdir()?;
    effect.export(dir.path(), &[Target::WebGPU], None)?;
    let mut files = BTreeMap::new();
    for path in exported_files(dir.path())? {
        files.insert(file_name(&path)?.to_owned(), fs::read_to_string(path)?);
    }
    Ok(json!({"source":INK,"files":files}))
}

fn item(index: usize, file: &Path, effect: &Picture, seconds: f32, samples: u32) -> Result<Value> {
    let [width, height] = effect.size();
    let name = file_name(file)?;
    let title = file.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = file
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let model = matches!(ext.as_str(), "obj" | "gltf" | "glb");
    let source = if model {
        format!("draw({})\n", serde_json::to_string(name)?)
    } else {
        fs::read_to_string(file)?
    };
    let mut scene = Scene::compile(
        &source,
        file.parent().unwrap_or(Path::new(".")),
        width,
        height,
    )?;
    scene.set_aa(samples)?;
    scene.set_time(seconds)?;
    let dir = tempfile::tempdir()?;
    let spec = scene.export_with_variants(dir.path(), &[Target::WebGPU], None, true)?;
    let frame = scene.render_cpu();
    let ink = effect.render_cpu(std::slice::from_ref(&frame.color))?;
    let short = title
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect::<String>();
    let label = if model {
        ext.to_ascii_uppercase()
    } else {
        "FFGPU".to_owned()
    };
    Ok(json!({
        "id":format!("scene-{}-{}",index+1,short),
        "title":title, "filename":format!("{title}.ff"),
        "source":source, "summary":label,
        "stats":spec["stats"], "animated":spec["animated"],"time":seconds,
        "color":png(&frame.color)?, "depth":png(&frame.depth_image())?, "ink":png(&ink)?,
        "archive":archive(dir.path())?
    }))
}

// Source comments and file names may contain HTML. Never allow user text to end
// the module's script tag or to be interpreted as part of the page template.
fn inline(out: &mut impl Write, value: &Value) -> Result<()> {
    let safe = serde_json::to_string(value)?.replace('<', "\\u003c");
    out.write_all(safe.as_bytes())?;
    Ok(())
}

pub fn write(
    files: &[PathBuf],
    out: &Path,
    size: [u32; 2],
    time: f32,
    samples: u32,
    lang: Language,
) -> Result<()> {
    let [width, height] = size;
    ensure!(
        out.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("html")),
        "Preview file must have an .html extension"
    );
    ensure!(time.is_finite(), "time must be finite");
    if let Ok(dest) = out.canonicalize() {
        for file in files {
            ensure!(
                file.canonicalize()? != dest,
                "Output must not overwrite the input"
            );
        }
    }
    let effect = Picture::compile(INK, width, height)?;
    let labels =
        serde_json::to_string(include_str!("../examples/viewer.zh.txt"))?.replace('<', "\\u003c");
    let locale = if lang == Language::Zh {
        "zh-Hans"
    } else {
        "en"
    };
    let template = TEMPLATE
        .replacen(
            r#"<html lang="en">"#,
            &format!(r#"<html lang="{locale}">"#),
            1,
        )
        .replace(
            "/*VIEWER_LANGUAGE*/",
            include_str!("../examples/viewer.mjs"),
        )
        .replace("/*VIEWER_LABELS*/\"\"", &labels)
        .replace("/*SCENE_RUNTIME*/", include_str!("../runtime/scene.mjs"))
        .replace("/*RENDER_RUNTIME*/", include_str!("../runtime/render.mjs"));
    let (head, tail) = template
        .split_once("/*SCENE_DATA*/null")
        .context("Missing preview data placeholder")?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut writer = BufWriter::new(tmp.as_file_mut());
        write!(
            writer,
            "{head}{{\"width\":{width},\"height\":{height},\"inkProgram\":"
        )?;
        inline(&mut writer, &ink_program(&effect)?)?;
        writer.write_all(b",\"items\":[")?;
        for (i, file) in files.iter().enumerate() {
            if i > 0 {
                writer.write_all(b",")?;
            }
            inline(
                &mut writer,
                &item(i, file, &effect, time, samples)
                    .with_context(|| format!("Could not package preview for {}", file.display()))?,
            )?;
        }
        writer.write_all(b"]}")?;
        writer.write_all(tail.as_bytes())?;
        writer.flush()?;
    }
    tmp.persist(out)?;
    println!(
        "{} · {} {} · {}",
        lang.text("Created WebGPU preview"),
        lang.text("scenes"),
        files.len(),
        out.display()
    );
    Ok(())
}
