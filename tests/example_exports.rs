//! Reference data for the browser and optional independent macOS hosts.
//! All GPU work runs in consumers of the exported files. This test can use a compiler-only build.
use anyhow::{Context, Result, ensure};
use ffgpu::{
    Compiler, Program, Target, compare, cpu, demo_data,
    render::{Picture, load_image, max_error, save_png},
    scene::Frame,
};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, process::Command};

const SIZE: [u32; 2] = [321, 197];

fn write_floats(file: &Path, values: &[f32]) -> Result<()> {
    let mut dest = std::io::BufWriter::new(fs::File::create(file)?);
    for value in values {
        dest.write_all(&value.to_le_bytes())?;
    }
    dest.flush()?;
    Ok(())
}

// Native examples accept shaped JSON. Avoid allocating a large tree of individual numbers.
fn tensor_json(out: &mut Vec<u8>, dims: &[u32], data: &[f32]) -> Result<()> {
    if dims.is_empty() {
        serde_json::to_writer(out, &data[0])?;
    } else if dims.len() == 1 {
        serde_json::to_writer(out, data)?;
    } else {
        out.push(b'[');
        for (i, row) in data.chunks_exact(data.len() / dims[0] as usize).enumerate() {
            if i != 0 {
                out.push(b',');
            }
            tensor_json(out, &dims[1..], row)?;
        }
        out.push(b']');
    }
    Ok(())
}

fn execute(cmd: &mut Command) -> Result<Vec<u8>> {
    let result = cmd.output().with_context(|| format!("Running {cmd:?}"))?;
    ensure!(
        result.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(result.stdout)
}

fn generate(program: &Program, dir: &Path, apis: &[&str]) -> Result<Value> {
    let manifest = program.export(dir, &Target::ALL)?;
    let mut result = json!({"kind": program.kind(), "hosts":{}});
    let hosts = apis.iter().copied().map(|api| {
        let mut cmd = Command::new("target/ffgpu-native");
        cmd.arg(api).arg(dir);
        (api, cmd)
    });
    match program {
        Program::Compute(graph) => {
            let inputs = demo_data(graph);
            let expected = cpu(graph, &inputs)?;
            write_floats(&dir.join("expected.f32"), &expected)?;
            for entry in manifest["inputs"]
                .as_array()
                .context("Missing tensor inputs")?
            {
                if let Some(name) = entry["name"].as_str() {
                    let file = format!("input-{}.f32", entry["slot"]);
                    write_floats(&dir.join(file), &inputs[name])?;
                }
            }
            if apis.iter().any(|api| *api != "opengl") {
                let mut data = vec![b'{'];
                for (i, (name, shape)) in graph.inputs().iter().enumerate() {
                    if i != 0 {
                        data.push(b',');
                    }
                    serde_json::to_writer(&mut data, name)?;
                    data.push(b':');
                    tensor_json(&mut data, shape.dims(), &inputs[name])?;
                }
                data.push(b'}');
                fs::write(dir.join("inputs.json"), data)?;
            }
            for (api, mut cmd) in hosts {
                if api == "opengl" {
                    continue; // macOS CGL 4.1 has no compute dispatch.
                }
                let output = execute(
                    cmd.args(["--full", "--data"])
                        .arg(format!("@{}", dir.join("inputs.json").display())),
                )?;
                #[derive(serde::Deserialize)]
                struct Tensor {
                    shape: Vec<u32>,
                    values: Vec<f32>,
                    truncated: bool,
                }
                let tensor: Tensor = serde_json::from_slice(&output)?;
                ensure!(
                    !tensor.truncated && tensor.shape == graph.output_shape().dims(),
                    "Bad tensor shape"
                );
                result["hosts"][api] = json!({"max_abs":compare(&tensor.values, &expected)?});
            }
        }
        Program::Render(picture) => {
            let mut inputs = vec![];
            for (index, _) in picture.inputs().iter().enumerate() {
                let formula = ["rgb(u,v,.35)", "rgb(.7,1-u,v)"][index];
                let image = Picture::compile(formula, SIZE[0], SIZE[1])?.render_cpu(&[])?;
                let binding = &manifest["inputs"][index]["binding"];
                fs::write(dir.join(format!("input-{binding}.rgba")), image.as_raw())?;
                if !apis.is_empty() {
                    save_png(&image, &dir.join(format!("input-{index}.png")))?;
                }
                inputs.push(image);
            }
            let expected = picture.render_cpu(&inputs)?;
            fs::write(dir.join("expected.rgba"), expected.as_raw())?;
            for (api, mut cmd) in hosts {
                for i in 0..inputs.len() {
                    cmd.arg("-i").arg(dir.join(format!("input-{i}.png")));
                }
                let png = dir.join(format!("{api}.png"));
                execute(cmd.arg("-o").arg(&png))?;
                let delta = max_error(&load_image(&png)?, &expected)?;
                ensure!(delta <= 2, "{api}: image channel error {delta}");
                result["hosts"][api] = json!({"max_channel_error":delta});
            }
        }
        Program::Scene(scene) => {
            let expected = scene.render_cpu();
            fs::write(dir.join("expected.rgba"), expected.color.as_raw())?;
            write_floats(&dir.join("expected.depth"), &expected.depth)?;
            for (api, mut cmd) in hosts {
                let png = dir.join(format!("{api}.png"));
                let depth = dir.join(format!("{api}.f32"));
                execute(cmd.arg("-o").arg(&png).arg("--depth-raw").arg(&depth))?;
                let bytes = fs::read(depth)?;
                let (values, tail) = bytes.as_chunks::<4>();
                ensure!(tail.is_empty());
                let actual = Frame {
                    color: load_image(&png)?,
                    depth: values.iter().copied().map(f32::from_le_bytes).collect(),
                };
                ensure!(actual.depth.iter().all(|z| (0.0..=1.0).contains(z)));
                let diff = actual.compare(&expected)?;
                ensure!(diff.passes(), "{api}: {diff:?}");
                result["hosts"][api] = serde_json::to_value(diff)?;
            }
        }
    }
    Ok(result)
}

#[test]
#[ignore = "writes WebGPU comparison fixtures and optionally runs target/ffgpu-native"]
fn exported_examples() -> Result<()> {
    let backends = std::env::var("FFGPU_EXAMPLE_HOSTS").unwrap_or_default();
    let apis: Vec<_> = backends.split(',').filter(|s| !s.is_empty()).collect();
    ensure!(
        apis.iter()
            .all(|s| matches!(*s, "metal" | "opengl" | "vulkan"))
    );
    let root = Path::new("target/example-exports");
    let mut report = json!({"version":env!("CARGO_PKG_VERSION"), "size":SIZE, "examples":{}});
    let mut sources = fs::read_dir("examples")?.collect::<std::io::Result<Vec<_>>>()?;
    sources.sort_by_key(|entry| entry.file_name());
    for file in sources {
        let path = file.path();
        if path.extension().is_none_or(|ext| ext != "ff") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .context("Expected UTF-8")?;
        let mut p = Program::load(&path)?;
        if !matches!(p, Program::Compute(_)) {
            p = Compiler {
                size: Some(SIZE),
                ..Default::default()
            }
            .load(&path)?;
        }
        report["examples"][name] =
            generate(&p, &root.join(name), &apis).with_context(|| format!("Example {name}"))?;
        eprintln!("{name} OK");
    }
    fs::write(root.join("index.json"), serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
