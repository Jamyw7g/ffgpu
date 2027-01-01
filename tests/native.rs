#![cfg(feature = "native")]
//! End-to-end tests for the standalone host. No expected.* files are written.
#![cfg(target_os = "macos")]
use anyhow::{Result, ensure};
use ffgpu::{
    render::{Picture, load_image, max_error},
    scene::{Frame, Scene},
};
use std::{fs, path::Path, process::Command};

fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "{cmd:?} failed. {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn read_frame(png: &Path, raw: &Path) -> Result<Frame> {
    let depth_bytes = fs::read(raw)?;
    let (values, tail) = depth_bytes.as_chunks::<4>();
    ensure!(tail.is_empty(), "Partial depth value");
    Ok(Frame {
        color: load_image(png)?,
        depth: values.iter().copied().map(f32::from_le_bytes).collect(),
    })
}

#[test]
#[ignore = "run scripts/build-native first, then set FFGPU_TEST_BACKEND to metal, opengl or vulkan"]
fn standalone_packages() -> Result<()> {
    let backend = std::env::var("FFGPU_TEST_BACKEND").unwrap_or_else(|_| "metal".into());
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let package = |name: &str| root.join(format!("{name} package"));
    let build = |name: &str, options: &[&str]| -> Result<()> {
        run(Command::new(env!("CARGO_BIN_EXE_ffgpu"))
            .args(["compile", &format!("examples/{name}.ff"), "-t", &backend])
            .args(options)
            .arg("-o")
            .arg(package(name)))?;
        assert!(!package(name).join("expected.rgba").exists());
        Ok(())
    };
    let host = |name: &str| {
        let mut cmd = Command::new("target/ffgpu-native");
        cmd.arg(&backend).arg(package(name));
        cmd
    };
    let png = root.join("result.png");
    let raw = root.join("depth.f32");
    let (w, h) = (321, 197);
    let size = "321x197";
    for name in ["paint", "studio", "transparency"] {
        build(name, &["--size", size, "--variants"])?;
        let mut scene = Scene::load(Path::new(&format!("examples/{name}.ff")), w, h)?;
        scene.set_aa(4)?;
        for generic in [false, true] {
            let mut cmd = host(name);
            if generic {
                cmd.arg("--generic");
            }
            let time = if generic { 0.375 } else { 1.25 };
            scene.set_time(time)?;
            run(cmd
                .arg("--time")
                .arg(time.to_string())
                .arg("-o")
                .arg(&png)
                .arg("--depth-raw")
                .arg(&raw))?;
            let frame = read_frame(&png, &raw)?;
            let diff = frame.compare(&scene.render_cpu())?;
            eprintln!("{backend} {name} generic={generic} {diff:?}");
            ensure!(diff.passes(), "{name} mismatch");
        }
    }
    let original = root.join("gradient.png");
    build("gradient", &["--size", size])?;
    run(host("gradient").arg("-o").arg(&original))?;
    let source = load_image(&original)?;
    let expected =
        Picture::compile(&fs::read_to_string("examples/gradient.ff")?, w, h)?.render_cpu(&[])?;
    ensure!(max_error(&source, &expected)? <= 1, "Unexpected gradient");
    for name in ["lens", "portrait", "layers"] {
        build(name, &["--size", size])?;
        let mut cmd = host(name);
        cmd.arg("-i").arg(&original);
        let mut images = vec![source.clone()];
        if name == "layers" {
            let second = Path::new("examples/models/pattern.png");
            cmd.arg("-i").arg(second);
            images.push(load_image(second)?);
        }
        run(cmd.arg("-o").arg(&png))?;
        let picture = Picture::compile(&fs::read_to_string(format!("examples/{name}.ff"))?, w, h)?;
        let error = max_error(&load_image(&png)?, &picture.render_cpu(&images)?)?;
        eprintln!("{backend} {name} max={error}");
        ensure!(error <= 2, "{name} mismatch");
    }
    if backend != "opengl" {
        build("affine", &[])?;
        for (data, expected) in [
            ("@examples/affine.json", [0, 0, 1, 5, 11]),
            (r#"{"x":[1,2,3,4,5]}"#, [3, 5, 7, 9, 11]),
        ] {
            let out = run(host("affine").args(["--data", data]))?;
            let value: serde_json::Value = serde_json::from_slice(&out)?;
            assert_eq!(value["values"], serde_json::json!(expected));
        }
        let err = host("affine").args(["--data", r#"{"x":[1]}"#]).output()?;
        assert!(!err.status.success());
        ensure!(
            String::from_utf8_lossy(&err.stderr).contains("shape"),
            "Missing shape diagnostic"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a GPU and the standalone host from scripts/build-native"]
fn one_program_two_paths() -> Result<()> {
    use ffgpu::{Compiler, Device, Inputs, Output, Runtime, Target};
    let api = std::env::var("FFGPU_TEST_BACKEND").unwrap_or_else(|_| "metal".into());
    let (device, target) = match api.as_str() {
        "metal" => (Device::Metal, Target::Metal),
        "opengl" => (Device::Opengl, Target::OpenGL),
        "vulkan" => (Device::Vulkan, Target::Vulkan),
        _ => anyhow::bail!("Expected metal, opengl or vulkan"),
    };
    let runtime = Runtime::open(device)?;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    for name in ["affine", "gradient", "ball"] {
        if name == "affine" && device == Device::Opengl {
            continue; // macOS CGL provides graphics only.
        }
        let compute = name == "affine";
        let program = Compiler {
            size: (!compute).then_some([193, 117]),
            ..Default::default()
        }
        .load(format!("examples/{name}.ff"))?;
        let inputs = if compute {
            Inputs::vector("x", [-3., -1., 0., 2., 5.])
        } else {
            Inputs::None
        };
        // No serialization or external code in the direct path. The separate
        // process then receives only files emitted from the same Program.
        let direct = runtime.run(&program, inputs)?;
        let dir = root.join(name);
        program.export(&dir, &[target])?;
        let mut host = Command::new("target/ffgpu-native");
        host.arg(&api).arg(dir);
        let png = root.join("output.png");
        match direct {
            Output::Tensor { values, shape } => {
                let bytes = run(host.args(["--data", "@examples/affine.json"]))?;
                let json: serde_json::Value = serde_json::from_slice(&bytes)?;
                assert_eq!(json["shape"], serde_json::json!(shape.dims()));
                assert_eq!(
                    values,
                    serde_json::from_value::<Vec<f32>>(json["values"].clone())?
                );
            }
            Output::Picture(image) => {
                run(host.arg("-o").arg(&png))?;
                assert!(max_error(&image, &load_image(&png)?)? <= 1);
            }
            Output::Scene(frame) => {
                let depth = root.join("output.f32");
                run(host.arg("-o").arg(&png).arg("--depth-raw").arg(&depth))?;
                let native = read_frame(&png, &depth)?;
                let diff = native.compare(&frame)?;
                ensure!(diff.passes(), "{api} direct vs exported {diff:?}");
            }
        }
    }
    Ok(())
}
