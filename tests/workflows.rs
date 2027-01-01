#![cfg(feature = "native")]
//! The same source, sizes and sample rules must work in both public workflows.
use anyhow::{Result, ensure};
use ffgpu::{
    Compiler, Device, Inputs, Kind, Output, Program, Runtime, Target, render::*, scene::Scene,
};
use std::{fs, path::Path, process::Command};

#[test]
fn every_example_has_a_consistent_program_kind() -> Result<()> {
    for e in fs::read_dir("examples")? {
        let path = e?.path();
        if !path.extension().is_some_and(|x| x == "ff") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let expected = match name {
            "ball" | "boat" | "depth" | "paint" | "shaders" | "studio" | "tiles"
            | "transparency" | "vase" | "wave" => Kind::Scene,
            "gradient" | "ink" | "layers" | "lens" | "mono" | "portrait" | "poster" | "sunset" => {
                Kind::Render
            }
            _ => Kind::Compute,
        };
        assert_eq!(Program::load(&path)?.kind(), expected, "{name}");
    }
    assert_eq!(
        Program::load("examples/models/vase.glb")?.kind(),
        Kind::Scene
    );
    assert_eq!(
        Program::compile("# draw(cube())\nu=[1,2]; u+1")?.kind(),
        Kind::Compute
    );
    assert_eq!(
        Program::compile("image=input(3); image*image")?.kind(),
        Kind::Compute
    );
    assert_eq!(Program::compile("0.375")?.kind(), Kind::Compute);
    assert_eq!(Program::compile("x + y")?.kind(), Kind::Render);
    assert_eq!(Program::compile("x=2; y=4; x+y")?.kind(), Kind::Compute);
    assert!(
        Compiler {
            size: Some([2, 3]),
            ..Default::default()
        }
        .load("examples/hello.ff")
        .is_err()
    );
    assert_eq!(
        Compiler {
            kind: Some(Kind::Render),
            ..Default::default()
        }
        .compile("0.375")?
        .kind(),
        Kind::Render
    );
    Ok(())
}

#[test]
fn one_runtime_keeps_compiled_programs_and_independent_results() -> Result<()> {
    let runtime = Runtime::open(Device::Cpu)?;
    let x = || Inputs::vector("x", [-1., 2., -3., 4.]);
    assert_eq!(
        runtime.eval("relu(x*2+1)", x())?.values()?,
        [0., 5., 0., 9.]
    );
    let Output::Tensor { shape, values } = runtime.eval("x = input(2,2); x @ x", x())? else {
        unreachable!()
    };
    assert_eq!(shape.dims(), &[2, 2]);
    assert_eq!(values, [-5., 6., -9., 10.]);
    assert!(runtime.eval("x = input(2,3); x", x()).is_err());
    assert!(runtime.eval("1.0", x()).is_err());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("implicit.ff");
    fs::write(&file, "x*x")?;
    assert_eq!(runtime.load(file, x())?.run()?.values()?, [1., 4., 9., 16.]);
    let image = RgbaImage::new(13, 7);
    let result = runtime.eval("invert(image)", Inputs::Images(vec![image]))?;
    assert_eq!(result.color()?.dimensions(), (13, 7));
    let op = Program::load("examples/affine.ff")?;
    let mut job = runtime.prepare(
        &op,
        Inputs::Tensors([("x".into(), vec![-3., -1., 0., 2., 5.])].into()),
    )?;
    let y = job.run()?;
    assert_eq!(y.values()?, [0., 0., 1., 5., 11.]);
    job.write("x", &[1., 2., 3., 4., 5.])?;
    assert_eq!(job.run()?.values()?, [3., 5., 7., 9., 11.]);
    assert!(job.write("x", &[0.]).is_err());
    assert!(job.write("x", &[f32::NAN; 5]).is_err());
    assert!(job.set_time(0.).is_err());
    assert_eq!(y.values()?, [0., 0., 1., 5., 11.]);
    let c = Compiler {
        size: Some([57, 35]),
        ..Default::default()
    };
    let scene = c.load("examples/ball.ff")?;
    let mut draw = runtime.prepare(&scene, Inputs::None)?;
    let Output::Scene(frame) = draw.run()? else {
        unreachable!()
    };
    assert_eq!(frame.depth.len(), 57 * 35);
    assert!(frame.depth.iter().any(|z| *z < 1.));
    draw.set_camera([1., 1., 3.], [0.; 3])?;
    assert_ne!(frame.color, *draw.run()?.color()?);
    let mut filter = runtime.prepare(
        &c.compile("invert(image)")?,
        Inputs::Images(vec![frame.color]),
    )?;
    let out = filter.run()?;
    assert_eq!(out.color()?.dimensions(), (57, 35));
    assert!(filter.upload(vec![RgbaImage::new(1, 1)]).is_err());
    filter.upload(vec![RgbaImage::new(57, 35)])?;
    assert_eq!(filter.run()?.color()?.get_pixel(0, 0).0, [255, 255, 255, 0]);
    assert!(
        runtime
            .prepare(&scene, Inputs::Tensors(Default::default()))
            .is_err()
    );
    assert!(runtime.prepare(&op, Inputs::None).is_err());
    Ok(())
}

#[test]
fn compile_is_device_independent_and_exports_the_same_program() -> Result<()> {
    let c = Compiler {
        size: Some([51, 33]),
        samples_per_pixel: Some(4),
        ..Default::default()
    };
    for p in [
        Program::load("examples/affine.ff")?,
        c.load("examples/gradient.ff")?,
        c.load("examples/ball.ff")?,
    ] {
        let dir = tempfile::tempdir()?;
        let m = p.export(dir.path(), &Target::ALL)?;
        assert_eq!(m["kind"], serde_json::to_value(p.kind())?);
        assert_eq!(m["targets"], serde_json::to_value(Target::ALL)?);
        assert_eq!(
            m,
            serde_json::from_slice::<serde_json::Value>(&fs::read(
                dir.path().join("manifest.json")
            )?)?
        );
        assert!(dir.path().join("program.mjs").is_file());
        if p.kind() == Kind::Scene {
            assert_eq!(m["resolve"]["width"], 102);
            assert_eq!(m["output"]["width"], 51);
            assert_eq!(
                m["resolve"]["stages"][1]["shaders"]
                    .as_array()
                    .unwrap()
                    .len(),
                5
            );
        }
        let metal = tempfile::tempdir()?;
        p.export(metal.path(), &[Target::Metal])?;
        assert!(!metal.path().join("program.mjs").exists());
    }
    Ok(())
}

#[test]
fn both_cli_paths_use_the_same_front_end() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cli = || Command::new(env!("CARGO_BIN_EXE_ffgpu"));
    for (name, expected) in [
        ("affine", "compute"),
        ("gradient", "render"),
        ("ball", "scene"),
    ] {
        let file = format!("examples/{name}.ff");
        let png = dir.path().join(format!("{name}.png"));
        let dest = dir.path().join(name);
        let mut run = cli();
        let mut compile = cli();
        run.args(["run", &file, "--device", "cpu", "--json"]);
        compile
            .args(["compile", &file, "-t", "metal,webgpu", "-o"])
            .arg(&dest);
        if expected == "compute" {
            run.args(["--data", "@examples/affine.json"]);
        } else {
            for cmd in [&mut run, &mut compile] {
                cmd.args(["--size", "83x49"]);
            }
            run.arg("-o").arg(&png);
        }
        let r = run.output()?;
        ensure!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        let d: serde_json::Value = serde_json::from_slice(&r.stdout)?;
        let b = compile.output()?;
        ensure!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
        let m: serde_json::Value = serde_json::from_slice(&fs::read(dest.join("manifest.json"))?)?;
        assert_eq!(m["kind"], expected);
        if expected == "compute" {
            assert_eq!(d["shape"], m["output"]["shape"]);
            assert_eq!(d["values"], serde_json::json!([0., 0., 1., 5., 11.]));
        } else {
            assert_eq!(d["kind"], m["kind"]);
            assert_eq!(d["samples_per_pixel"], m["samples_per_pixel"]);
            assert_eq!(image::image_dimensions(&png)?, (83, 49));
        }
    }
    Ok(())
}

#[test]
fn sample_coverage_transparency_depth_and_large_dimensions() -> Result<()> {
    let coverage = "rgba(1,0,0,x < .5)";
    let mut p = Picture::compile(coverage, 1, 1)?;
    p.set_aa(4)?;
    assert_eq!(p.render_cpu(&[])?.get_pixel(0, 0).0, [255, 0, 0, 128]);
    assert!(p.set_aa(3).is_err());
    p.check()?;
    let mut photo = Picture::compile("image", 2, 1)?;
    photo.set_aa(16)?;
    let pixels = RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
    assert_eq!(photo.render_cpu(std::slice::from_ref(&pixels))?, pixels);
    let src = "background([0,0,0,0]); draw(triangle([-1,-1,.3],[1,-1,.3],[-1,1,.3]),vertex=vec4(position,1),fragment=[1,0,0])";
    let mut scene = Scene::compile(src, Path::new("."), 9, 9)?;
    let baseline = scene.render_cpu();
    assert!(baseline.color.pixels().all(|p| p[3] == 0 || p[3] == 255));
    for n in [4, 16] {
        scene.set_aa(n)?;
        let f = scene.render_cpu();
        assert_eq!(f.color.dimensions(), (9, 9));
        assert_eq!(f.depth.len(), 81);
        assert!(f.color.pixels().any(|p| p[3] > 0 && p[3] < 255));
        for (p, z) in f.color.pixels().zip(f.depth) {
            if p[3] == 0 {
                assert_eq!(z, 1.);
            } else {
                assert_eq!(p[0], 255);
                assert!((z - 0.3).abs() < 1e-6);
            }
        }
    }
    let mut wide = Scene::compile(src, Path::new("."), 16384, 7)?;
    assert!(wide.set_aa(4).is_err());
    assert_eq!(wide.raster_size(), [16384, 7]);
    assert_eq!(wide.render_cpu().color.dimensions(), (16384, 7));
    let stripe = Picture::compile("shift(u,0,16384)", 16384, 3)?.render_cpu(&[])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("stripe.png");
    save_png(&stripe, &path)?;
    assert_eq!(load_image(&path)?, stripe);
    assert!(Picture::compile("u", 0, 16384).is_err());
    assert!(Picture::compile("u", 16385, 1).is_err());
    Ok(())
}

fn exercise_filters(device: Device) -> Result<()> {
    let rt = Runtime::open(device)?;
    assert_eq!(rt.is_cpu(), device == Device::Cpu);
    let c = Compiler {
        size: Some([137, 79]),
        ..Default::default()
    };
    let scene = c.load("examples/ball.ff")?;
    let mut job = rt.prepare(&scene, Inputs::None)?;
    let original = job.run()?;
    let reference = Picture::compile("gray(image)", 137, 79)?
        .render_cpu(std::slice::from_ref(original.color()?))?;
    assert!(job.then(&scene).is_err());
    assert!(job.filter("rgb(u,v,.5)").is_err());
    assert!(job.filter("image + image2").is_err());
    assert_eq!(job.kind(), Kind::Scene);
    job.filter("gray(image)")?;
    assert_eq!(job.kind(), Kind::Render);
    let first = job.run()?;
    assert!(max_error(&reference, first.color()?)? <= 1);
    let resample = Compiler {
        size: Some([71, 51]),
        ..Default::default()
    }
    .compile("invert(image2)")?;
    job.then(&resample)?.filter("invert(image)")?;
    let result = job.run()?;
    if !rt.is_cpu() {
        assert_eq!(job.benchmark(3)?.samples, 3);
    }
    let expected =
        Picture::compile("image", 71, 51)?.render_cpu(std::slice::from_ref(first.color()?))?;
    assert!(max_error(&expected, result.color()?)? <= 2);
    assert_eq!(original.color()?.dimensions(), (137, 79));
    job.set_time(1.0)?;
    job.set_camera([1., 1., 3.], [0.; 3])?;
    assert_ne!(result.color()?, job.run()?.color()?);

    let p = c.compile("invert(image)")?;
    let pixels = |r| RgbaImage::from_pixel(137, 79, image::Rgba([r, 23, 11, 211]));
    let mut filter = rt.prepare(&p, Inputs::Images(vec![pixels(7)]))?;
    filter.filter("invert(image)")?;
    assert_eq!(filter.run()?.color()?, &pixels(7));
    assert!(filter.upload(vec![RgbaImage::new(137, 78)]).is_err());
    filter.upload(vec![pixels(182)])?;
    assert_eq!(filter.run()?.color()?, &pixels(182));
    assert_eq!(filter.run()?.color()?, &pixels(182));
    let mut two = rt.prepare(
        &c.compile("mix(image,image2,.25)")?,
        Inputs::Images(vec![pixels(120), pixels(200)]),
    )?;
    two.filter("invert(invert(image))")?;
    assert!(max_error(two.run()?.color()?, &pixels(140))? <= 1);
    if device != Device::Opengl || !cfg!(target_os = "macos") {
        let mut op = rt.load("examples/hello.ff", Inputs::None)?;
        assert!(op.filter("gray(image)").is_err());
        assert!(op.run()?.values()?.iter().all(|v| v.is_finite()));
    } else {
        assert!(rt.load("examples/hello.ff", Inputs::None).is_err());
    }
    Ok(())
}

#[test]
fn filter_order_updates_and_result_lifetime() -> Result<()> {
    exercise_filters(Device::Cpu)
}

#[test]
#[ignore = "requires the selected GPU"]
fn resident_picture_and_scene_filters() -> Result<()> {
    use clap::ValueEnum;
    let name = std::env::var("FFGPU_TEST_BACKEND").unwrap_or_else(|_| "gpu".into());
    exercise_filters(Device::from_str(&name, true).map_err(anyhow::Error::msg)?)
}
