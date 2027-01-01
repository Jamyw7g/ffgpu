//! These tests run even when built without the native GPU runtime.
use anyhow::Result;
use ffgpu::{AssetMap, Compiler, Program, Target};
use std::{fs, path::Path};

#[test]
fn disk_and_memory_assets_generate_the_same_native_files() -> Result<()> {
    let mut files = AssetMap::new();
    for f in fs::read_dir("examples/models")? {
        let path = f?.path();
        if path.is_file() && !path.extension().is_some_and(|e| e == "ff") {
            files.insert(path.strip_prefix("examples")?.into(), fs::read(path)?);
        }
    }
    let compiler = Compiler {
        size: Some([97, 61]),
        ..Default::default()
    };
    for name in [
        "vase", "boat", "tiles", "studio", "ball", "gradient", "wave",
    ] {
        let file = format!("examples/{name}.ff");
        let source = fs::read_to_string(&file)?;
        let from_disk = compiler.load(&file)?.emit(&Target::ALL)?;
        let from_memory = compiler
            .compile_with_assets(&source, &files)?
            .emit(&Target::ALL)?;
        assert_eq!(from_disk.manifest, from_memory.manifest, "{name}");
        assert_eq!(from_disk.files.len(), from_memory.files.len());
        for (key, bytes) in &from_disk.files {
            assert!(from_memory.files[key] == *bytes, "{name}/{key}");
        }
    }
    files.remove(Path::new("models/pattern.png"));
    let scene = fs::read_to_string("examples/tiles.ff")?;
    assert!(compiler.compile_with_assets(&scene, &files).is_err());
    assert!(
        compiler
            .compile_with_assets("draw(\"examples/models/vase.glb\")", &files)
            .is_err()
    );
    assert!(
        compiler
            .compile_with_assets("draw(\"../models/vase.glb\")", &files)
            .is_err()
    );
    Ok(())
}

#[test]
fn compute_can_emit_shaders_and_bindings_without_files() -> Result<()> {
    let op = Program::compile("x=input(5); relu(x*2+1)")?;
    let pack = op.emit(&[Target::Metal, Target::Vulkan])?;
    assert_eq!(pack.manifest["kind"], "compute");
    let shaders = pack.manifest["stages"][0]["shaders"].as_array().unwrap();
    let msl = std::str::from_utf8(&pack.files[shaders[0]["file"].as_str().unwrap()])?;
    assert!(msl.contains(shaders[0]["entry"].as_str().unwrap()));
    let spv = &pack.files[shaders[1]["file"].as_str().unwrap()];
    assert_eq!(&spv[..4], &0x07230203u32.to_le_bytes());
    assert_eq!(pack.files.len(), 3);
    assert!(op.emit(&[]).is_err());
    Ok(())
}

#[test]
fn compiler_cli_and_in_memory_exports_match() -> Result<()> {
    use std::process::Command;
    let binary = env!("CARGO_BIN_EXE_ffgpu");
    let dir = std::env::temp_dir().join(format!("ffgpu-cli-export-{}", std::process::id()));
    fs::create_dir(&dir)?;
    for name in ["affine", "gradient", "ball"] {
        let path = format!("examples/{name}.ff");
        let out = dir.join(name);
        let checked = Command::new(binary)
            .args(["check", &path, "--json"])
            .output()?;
        assert!(
            checked.status.success(),
            "{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        let built = Command::new(binary)
            .args(["compile", &path, "-t", "all", "-o"])
            .arg(&out)
            .output()?;
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let pack = Program::load(&path)?.emit(&Target::ALL)?;
        assert_eq!(fs::read_dir(&out)?.count(), pack.files.len());
        for (file, bytes) in pack.files {
            assert!(fs::read(out.join(&file))? == bytes, "{name}/{file}");
        }
    }
    let Program::Compute(graph) = Program::load("examples/affine.ff")? else {
        unreachable!()
    };
    let plan = ffgpu::plan(&graph)?;
    let schedule = plan.defaults();
    let tuned = dir.join("measured");
    plan.export(&tuned, &[Target::WebGPU], &schedule)?;
    let pack = Program::Compute(graph).emit(&[Target::WebGPU])?;
    assert!(pack.files.contains_key("program.mjs"));
    for (file, bytes) in pack.files {
        assert!(fs::read(tuned.join(&file))? == bytes, "{file}");
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn native_command_encoders_are_standalone_and_target_specific() -> Result<()> {
    use ffgpu::Export;
    for name in ["affine", "predict", "lens", "ball", "studio"] {
        let p = Program::load(format!("examples/{name}.ff"))?;
        let pkg = Export::new(&Target::ALL).with_cpp(name).emit(&p)?;
        assert!(pkg.files.contains_key("program.mjs"));
        assert_eq!(pkg.files.keys().filter(|f| f.ends_with(".hpp")).count(), 4);
        assert_eq!(pkg.manifest["cpp"]["namespace"], format!("ff_{name}"));
        assert_eq!(pkg.manifest["cpp"]["headers"].as_object().unwrap().len(), 4);
        for api in ["metal", "vulkan", "opengl", "d3d"] {
            let header = pkg.manifest["cpp"]["headers"][api].as_str().unwrap();
            assert_eq!(header, format!("{name}.{api}.hpp"));
            let text = std::str::from_utf8(&pkg.files[header])?;
            assert!(text.contains(&format!("namespace ff_{name}::{api}")));
            assert!(!text.contains("#include \"ffgpu"));
            assert!(!text.contains("manifest.json"));
            if name == "affine" {
                let dispatch = match api {
                    "metal" => "dispatchThreadgroups",
                    "opengl" => "glDispatchCompute",
                    "vulkan" => "vkCmdDispatch",
                    _ => "list->Dispatch",
                };
                assert!(text.contains(dispatch));
                assert!(text.contains("output_bytes = 20;"));
            }
            if name == "studio" {
                assert!(text.contains("encode_resolve"));
                assert!(text.contains("mesh0.vertices"));
                assert!(text.contains("texture0.rgba"));
                assert!(text.contains("namespace uniform_offsets"));
                assert!(text.contains("time = 204;"));
            }
        }
    }
    let scene = ffgpu::Compiler {
        samples_per_pixel: Some(1),
        ..Default::default()
    }
    .load("examples/ball.ff")?;
    let gl = Export::new(&[Target::OpenGL])
        .with_cpp("single")
        .emit(&scene)?;
    let header = std::str::from_utf8(&gl.files["single.opengl.hpp"])?;
    assert!(header.contains("needs_resolve = false"));
    assert!(header.contains("encode_resolve"));
    let p = Program::compile("x=input(4); x")?;
    let only = [Target::Metal];
    let pkg = Export::new(&only).with_cpp("copy1").emit(&p)?;
    assert!(pkg.files.contains_key("copy1.metal.hpp"));
    assert!(!pkg.files.contains_key("program.mjs"));
    for name in ["", "1in", "a/b", "../ff", "a__b", "a b", "m;exit()"] {
        assert!(Export::new(&only).with_cpp(name).emit(&p).is_err());
    }
    assert!(
        Export::new(&[Target::WebGPU])
            .with_cpp("web")
            .emit(&p)
            .is_err()
    );
    Ok(())
}

#[test]
fn native_headers_agree_across_cli_library_and_selected_plan() -> Result<()> {
    use ffgpu::Export;
    let dir = std::env::temp_dir().join(format!("ffgpu-cpp-{}", std::process::id()));
    let binary = env!("CARGO_BIN_EXE_ffgpu");
    fs::create_dir(&dir)?;
    let targets = [Target::Metal, Target::Vulkan, Target::WebGPU];
    for name in ["predict", "lens", "studio"] {
        let path = format!("examples/{name}.ff");
        let out = dir.join(name);
        let built = std::process::Command::new(binary)
            .args([
                "compile",
                &path,
                "-t",
                "metal,vulkan,webgpu",
                "--cpp",
                name,
                "-o",
            ])
            .arg(&out)
            .output()?;
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let program = Program::load(&path)?;
        let export = Export::new(&targets).with_cpp(name);
        let pack = export.emit(&program)?;
        assert_eq!(fs::read_dir(&out)?.count(), pack.files.len());
        let from_disk: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
        assert_eq!(from_disk["cpp"], pack.manifest["cpp"]);
        for (file, bytes) in &pack.files {
            assert!(fs::read(out.join(file))? == *bytes, "{name}/{file}");
        }
        if let Program::Compute(graph) = &program {
            let plan = ffgpu::plan(graph)?;
            let folder = dir.join("scheduled");
            let manifest = export.write_plan(&plan, &plan.defaults(), &folder)?;
            assert_eq!(manifest, pack.manifest);
            for (file, bytes) in &pack.files {
                assert!(fs::read(folder.join(file))? == *bytes, "{name}/{file}");
            }
        }
    }
    let out = dir.join("invalid");
    let op = Program::load("examples/affine.ff")?;
    assert!(
        Export::new(&targets)
            .with_cpp("../bad")
            .write(&op, &out)
            .is_err()
    );
    assert!(
        Export::new(&[Target::D3D, Target::D3D])
            .write(&op, &out)
            .is_err()
    );
    assert!(!out.exists());
    fs::remove_dir_all(dir)?;
    Ok(())
}
