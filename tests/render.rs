#![cfg(feature = "native")]
use anyhow::{Context, Result, ensure};
use ffgpu::{Backend, Gpu, Target, render::*};
use image::{ImageFormat, Rgba};
use std::{fs, path::Path, process::Command};

fn pixel(src: &str) -> Result<[u8; 4]> {
    Ok(Picture::compile(src, 1, 1)?
        .render_cpu(&[])?
        .get_pixel(0, 0)
        .0)
}

#[test]
fn colors_coordinates_and_coverage() -> Result<()> {
    assert_eq!(pixel("rgb8(5, 90, 255)")?, [5, 90, 255, 255]);
    assert_eq!(pixel("rgba(-1, 0.5, 2, 0)")?, [0, 128, 255, 0]);
    assert_eq!(pixel("0.25")?, [64, 64, 64, 255]);
    assert_eq!(pixel("gray(rgba8(255, 0, 0, 77))")?, [54, 54, 54, 77]);
    assert_eq!(pixel("invert(rgba8(255, 0, 0, 77))")?, [0, 255, 255, 77]);
    assert_eq!(
        pixel("over(rgba(1, 0, 0, .5), rgba(0, 0, 1, .5))")?,
        [170, 0, 85, 191]
    );
    assert_eq!(pixel("over(rgba(0, 0, 1, 0), rgba(1, 1, 1, 0))")?, [0; 4]);
    assert_eq!(pixel("where(rgb(1,0,1)>.5,1,0)")?, [255, 0, 255, 255]);
    assert_eq!(
        pixel("rgb(fract(-0.75),smoothstep(0,1,0.5),length(0.3,0.4))")?,
        [64, 128, 128, 255]
    );
    let gradient = Picture::compile("rgb(u, v, x / width)", 2, 2)?.render_cpu(&[])?;
    assert_eq!(gradient.get_pixel(0, 0).0, [64, 64, 64, 255]);
    assert_eq!(gradient.get_pixel(1, 1).0, [191, 191, 191, 255]);
    let disk = Picture::compile("circle(.5,.5,.5)", 5, 3)?.render_cpu(&[])?;
    assert_eq!(disk.get_pixel(0, 1)[0], 0);
    assert_eq!(disk.get_pixel(1, 1)[0], 255);
    assert_eq!(disk.get_pixel(2, 0)[0], 255);
    assert_eq!(pixel("rect(.0,.0,1,1)")?, [255; 4]);
    Ok(())
}

#[test]
fn sampling_and_edge_pixels() -> Result<()> {
    let source = RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
    let draw = |s: &str, w| Picture::compile(s, w, 1)?.render_cpu(std::slice::from_ref(&source));
    assert_eq!(draw("image", 2)?, source);
    assert_eq!(draw("sample(image,u,v)", 2)?, source);
    assert_eq!(draw("image", 3)?.get_pixel(1, 0).0, [255, 0, 0, 128]);
    assert_eq!(
        draw("sample(image,-10,0)", 1)?.get_pixel(0, 0).0,
        [255, 0, 0, 255]
    );
    assert_eq!(draw("blur(image)", 2)?.get_pixel(1, 0).0, [255, 0, 0, 64]);
    assert_eq!(draw("blur(gray(image))", 2)?, draw("gray(blur(image))", 2)?);
    let shifted = draw("shift(shift(image,0,-1),0,1)", 2)?;
    assert!(shifted.pixels().all(|p| p.0 == [255, 0, 0, 255]));
    assert_eq!(
        Picture::compile("shift(u,0,1)", 2, 1)?
            .render_cpu(&[])?
            .get_pixel(0, 0)
            .0,
        [191, 191, 191, 255]
    );
    let left = draw("shift(image,0,-1)", 2)?;
    assert!(left.pixels().all(|p| p.0 == [255, 0, 0, 255]));
    let src = RgbaImage::from_pixel(3, 5, Rgba([0, 140, 210, 255]));
    let gray = Picture::compile("edges(image)", 3, 5)?.render_cpu(&[src])?;
    assert!(gray.pixels().all(|p| p.0 == [0, 0, 0, 255]));
    let picture = Picture::compile("a=blur(image);sample(image2,v,u)", 5, 3)?;
    assert_eq!(picture.inputs(), ["image2"]);
    assert!(!picture.fragment_wgsl().contains("tex0"));
    assert!(picture.render_cpu(&[]).is_err());
    Ok(())
}

#[test]
fn diagnostics_and_limits() -> Result<()> {
    for s in [
        "",
        "rgb(0,1)",
        "red(1)",
        "over(1,2)",
        "rgb(image,0,1)",
        "sample(1,0,1)",
        "shift(image,.5,0)",
        "sample(gray(image),u,v)",
        "x=1",
        "image=1",
        "a=input(4)",
        "[0,1,2,3]",
        "1@1",
        "max(image)",
        "softmax(image)",
        "arange(3)",
        "sum(image)",
        "smoothstep(1,1,u)",
        "circle(u,v,image)",
        "cos(foo)",
        "u=1",
        "where(u,1)",
    ] {
        assert!(Picture::compile(s, 1, 1).is_err(), "{s}");
    }
    assert!(Picture::compile("1", 0, 1).is_err());
    assert!(Picture::compile("1", 8193, 16384).is_ok());
    assert!(Picture::compile("1", 1, 16385).is_err());
    assert!(
        Picture::compile("image", 1, 1)?
            .render_cpu(&[RgbaImage::new(0, 1)])
            .is_err()
    );
    assert!(ffgpu::compile("rgb(0,1,0)", &Default::default()).is_err());
    Ok(())
}

#[test]
fn files_and_cli() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("ffgpu-png-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let src = Picture::compile("rgba(u,v,.1,.2)", 17, 13)?.render_cpu(&[])?;
    let input = dir.join("image.png");
    save_png(&src, &input)?;
    assert_eq!(load_image(&input)?, src);
    for format in [ImageFormat::Jpeg, ImageFormat::WebP] {
        let file = dir.join(format!("data.{format:?}"));
        image::DynamicImage::ImageRgba8(src.clone())
            .to_rgb8()
            .save_with_format(&file, format)?;
        assert_eq!(load_image(&file)?.dimensions(), src.dimensions());
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ffgpu"))
            .current_dir(&dir)
            .args(["render", "--device", "cpu"])
            .args(args)
            .output()
    };
    let result = run(&["--expr", "gray(image)", "-i", "image.png", "-o", "gray.png"])?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        load_image(&dir.join("gray.png"))?,
        Picture::compile("gray(image)", 17, 13)?.render_cpu(std::slice::from_ref(&src))?
    );
    assert!(
        run(&["-i", "image.png", "--size", "19x5"])?
            .status
            .success()
    );
    assert_eq!(load_image(&dir.join("render.png"))?.dimensions(), (19, 5));
    for args in [
        &["-i", "image.png", "-o", "image.png"][..],
        &["--expr", "gray(image)"],
        &["--expr", "u", "--size", "2x0"],
        &["--expr", "u", "-o", "x.jpg"],
        &["--expr", "1", "--verify"],
    ] {
        assert!(!run(args)?.status.success());
    }
    assert_eq!(load_image(&input)?, src);
    fs::remove_dir_all(dir)?;
    Ok(())
}

fn cases() -> Vec<(&'static str, &'static str)> {
    vec![
        ("gradient", include_str!("../examples/gradient.ff")),
        ("sunset", include_str!("../examples/sunset.ff")),
        ("portrait", include_str!("../examples/portrait.ff")),
        ("poster", include_str!("../examples/poster.ff")),
        ("layers", include_str!("../examples/layers.ff")),
        ("lens", include_str!("../examples/lens.ff")),
        ("mono", include_str!("../examples/mono.ff")),
        ("ink", include_str!("../examples/ink.ff")),
        ("blur", "blur(image)"),
        ("chained", "gray(blur(invert(image)))"),
        ("mask", "edges(blur(circle(.5,.5,.28)))"),
        ("edges", "edges(image)"),
        ("detail", "mix(sharpen(image), invert(image), .2)"),
        ("warp", "sample(image, 1-u+0.04*sin(v*9),v)"),
        ("mirror", "sample(image2, 1-u, v)"),
        ("alpha", "over(image2, shift(image,1,-2))"),
        ("compare", "where(image > .6, image, rgba(.8,.1,.7,1))"),
        (
            "shapes",
            "mix(rgb(0,0,0),rgb(1,1,1),max(rect(.1,.2,.25,.65),circle(.62,.6,.3)))",
        ),
        ("noise", "rgba(noise(-u*7,v*8),fract(v*13),abs(cos(u*2)),1)"),
        ("constant", "rgba8(35, 64, 90, 75)"),
    ]
}

fn fixture(src: &str) -> Result<(Picture, Vec<RgbaImage>)> {
    let pic = Picture::compile(src, 131, 73)?;
    let inputs = pic
        .inputs()
        .into_iter()
        .map(|name| {
            let (w, h) = if name == "image" { (131, 73) } else { (51, 41) };
            RgbaImage::from_fn(w, h, |x, y| {
                Rgba([
                    (x * 11 + y * 5) as u8,
                    (y * 17) as u8,
                    (x ^ y) as u8,
                    ((x + y * 31) * 7) as u8,
                ])
            })
        })
        .collect();
    Ok((pic, inputs))
}

fn packages(dir: &Path, fixtures: bool) -> Result<()> {
    for (name, src) in cases() {
        let (pic, images) = fixture(src)?;
        let folder = dir.join(name);
        let dxc = if fixtures {
            std::env::var_os("FFGPU_DXC").map(std::path::PathBuf::from)
        } else {
            None
        };
        let spec = pic
            .export(&folder, &Target::ALL, dxc.as_deref())
            .with_context(|| name)?;
        assert_eq!(spec["draw"]["vertex_count"], 3);
        assert_eq!(spec["inputs"].as_array().unwrap().len(), images.len());
        for stage in spec["stages"].as_array().unwrap() {
            let shaders = stage["shaders"].as_array().unwrap();
            assert_eq!(shaders.len(), 5);
            for item in shaders {
                let bytes = fs::read(folder.join(item["file"].as_str().unwrap()))?;
                assert!(!bytes.is_empty());
                if item["target"] == "opengl" {
                    assert!(bytes.starts_with(b"#version 410"));
                    if stage["kind"] == "fragment" {
                        assert_eq!(item["samplers"].as_object().unwrap().len(), images.len());
                    }
                }
                if item["target"] == "vulkan" {
                    assert_eq!(&bytes[..4], &[3, 2, 35, 7]);
                }
            }
        }
        if fixtures {
            let mut data = vec![];
            for (i, img) in images.iter().enumerate() {
                let file = format!("input{i}.rgba");
                fs::write(folder.join(&file), img.as_raw())?;
                data.push(
                    serde_json::json!({"file":file,"width":img.width(),"height":img.height()}),
                );
            }
            fs::write(folder.join("images.json"), serde_json::to_vec(&data)?)?;
            fs::write(
                folder.join("expected.rgba"),
                pic.render_cpu(&images)?.as_raw(),
            )?;
        }
    }
    Ok(())
}

#[test]
fn export_five_targets() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("ffgpu-pictures-{}", std::process::id()));
    packages(&dir, false)?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
#[ignore = "writes standalone packages and CPU images for external host tests"]
fn write_render_fixtures() -> Result<()> {
    packages(Path::new("out/render-fixtures"), true)
}

#[test]
#[ignore = "requires a graphics adapter"]
fn render_on_gpu() -> Result<()> {
    use clap::ValueEnum;
    let name = std::env::var("FFGPU_TEST_BACKEND").unwrap_or("auto".into());
    let gpu = Gpu::open(Backend::from_str(&name, true).map_err(anyhow::Error::msg)?)?;
    for (name, source) in cases() {
        let (pic, mut images) = fixture(source)?;
        let mut session = gpu.prepare_render(&pic, &images).with_context(|| name)?;
        assert_eq!(session.draw().width(), 131);
        for frame in 0..2 {
            if frame > 0 && !images.is_empty() {
                images[0].fill(127);
                session.upload(&images)?;
                assert!(session.upload(&[]).is_err());
            }
            let expected = pic.render_cpu(&images)?;
            let got = session.run()?;
            let diff = max_error(&expected, &got)?;
            println!("{} {name} frame {frame} max={diff}", gpu.backend);
            ensure!(diff <= 2, "{name} did not match the CPU, max={diff}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a graphics adapter"]
fn render_tuning_cache() -> Result<()> {
    use clap::ValueEnum;
    use ffgpu::{Options, Tune};
    let name = std::env::var("FFGPU_TEST_BACKEND").unwrap_or("auto".into());
    let gpu = Gpu::open(Backend::from_str(&name, true).map_err(anyhow::Error::msg)?)?;
    let cache = std::env::temp_dir().join(format!("ffgpu-render-cache-{}", std::process::id()));
    let (pic, inputs) = fixture("blur(gray(image))")?;
    let prepare = |mode, imgs: &[RgbaImage]| {
        gpu.prepare_render_with_options(
            &pic,
            imgs,
            &Options {
                tune: mode,
                verify: true,
                cache: Some(cache.clone()),
                samples: 5,
            },
        )
    };
    let first = prepare(Tune::Refresh, &inputs)?;
    let report = first.report();
    assert_eq!(report.source, "measured_cpu_checked");
    assert!(report.rejected.is_empty(), "{:?}", report.rejected);
    assert_eq!(report.trials.len(), 2);
    let best = report
        .trials
        .iter()
        .min_by(|a, b| a.timing.median_us.total_cmp(&b.timing.median_us))
        .unwrap();
    assert_eq!(best.name, report.selected);
    assert!(first.verified_error().unwrap() <= 2);
    let cached = prepare(Tune::Auto, &inputs)?;
    assert_eq!(cached.report().source, "cache");
    assert_eq!(cached.report().selected, report.selected);
    assert_eq!(cached.run()?, first.run()?);
    let resized = prepare(Tune::Auto, &[RgbaImage::new(13, 15)])?;
    assert_eq!(resized.report().source, "static");
    assert_eq!(resized.report().selected, "sized");
    let path = fs::read_dir(&cache)?.next().unwrap()?.path();
    fs::write(path, "corrupt")?;
    assert_eq!(prepare(Tune::Auto, &inputs)?.report().source, "static");
    assert_eq!(
        prepare(Tune::Baseline, &inputs)?.report().selected,
        "generic"
    );
    assert_eq!(prepare(Tune::Off, &inputs)?.report().selected, "sized");
    fs::remove_dir_all(cache)?;
    Ok(())
}
