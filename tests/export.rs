//! Optional external toolchain checks. No GPU needed.
use anyhow::{Context, Result, ensure};
use ffgpu::*;
use std::{fs, path::Path, process::Command};

fn check(program: &str, args: &[&str], dir: &Path) -> Result<()> {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| format!("start {program}"))?;
    ensure!(
        out.status.success(),
        "{program} {args:?}\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
#[ignore = "requires glslang and spirv-val on PATH"]
fn external_validators() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("ffgpu-validators-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let mut count = 0;
    for src in [
        "x=input(13,7); dx=shift(x,1,-1)-x; where(dx>0,clamp(dx,0,1),0)",
        "x=input(64); where(x<=0,-x,x)",
        "x=input(16,16);v=x@x;where(v>0,v,-v)",
        "x=input(3,137);softmax(x)",
        "x=input(3,513);softmax(x)",
        include_str!("../examples/linear.ff"),
        include_str!("../examples/attention.ff"),
        include_str!("../examples/dot.ff"),
        include_str!("../examples/map.ff"),
        include_str!("../examples/normalize.ff"),
        "x=input(17,19); y=input(19,27);relu(x@y)",
        "x=input(23,21); w=input(21,28); b=input(28); relu(x@w+b)",
        "x=input(64);exp(x)+sin(x)-cos(x)+tanh(x)+sqrt(abs(x))",
        "x=input(65);rowmax(x)",
        "softmax([-1000,0,1000])",
        "y=input(32); y*2 + 4",
        "3.5",
        "x=input(2,3); transpose(x)",
    ] {
        let g = compile(src, &Shapes::new())?;
        let p = plan(&g)?;
        for s in &p.stages {
            for c in s.candidates(&g) {
                let k = lower(&g, s, c)?;
                for a in translate(&k, &[Target::OpenGL, Target::Vulkan, Target::D3D])? {
                    let path = format!("shader.{}", a.target.extension());
                    fs::write(dir.join(&path), &a.bytes)?;
                    match a.target {
                        Target::OpenGL => check("glslang", &["-S", "comp", &path], &dir),
                        Target::Vulkan => {
                            check("spirv-val", &["--target-env", "vulkan1.0", &path], &dir)
                        }
                        Target::D3D => check(
                            "glslang",
                            &[
                                "-D", "-S", "comp", "-V", "-e", &a.entry, &path, "-o", "hlsl.spv",
                            ],
                            &dir,
                        ),
                        _ => unreachable!(),
                    }
                    .with_context(|| {
                        format!("{src} / {} / {:?} / {}", c.label(), a.target, dir.display())
                    })?;
                    count += 1;
                    if a.target == Target::OpenGL {
                        check(
                            "glslang",
                            &["-G", "-S", "comp", &path, "-o", "gl.spv"],
                            &dir,
                        )?;
                        check("spirv-val", &["--target-env", "opengl4.5", "gl.spv"], &dir)?;
                        count += 2;
                    }
                    if a.target == Target::D3D
                        && let Ok(dxc) = std::env::var("FFGPU_DXC")
                    {
                        check(
                            &dxc,
                            &[
                                "-T", "cs_6_0", "-HV", "2018", "-E", &a.entry, "-O3", "-Fo",
                                "out.dxil", &path,
                            ],
                            &dir,
                        )?;
                        ensure!(
                            fs::read(dir.join("out.dxil"))?.starts_with(b"DXBC"),
                            "missing DXIL"
                        );
                        count += 1;
                    }
                }
            }
        }
    }
    println!("{count} external validations");
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
#[ignore = "requires render fixtures, glslang and spirv-val"]
fn external_render_validators() -> Result<()> {
    let temp = std::env::temp_dir().join(format!("ffgpu-render-validators-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let mut pairs = 0;
    let scratch = temp.join("test.spv");
    let output = scratch.to_str().unwrap();
    for folder in fs::read_dir("out/render-fixtures")? {
        let dir = folder?.path();
        if !dir.is_dir() {
            continue;
        }
        check("glslang", &["-l", "picture.vert", "picture.frag"], &dir)?;
        let spec: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("manifest.json"))?)?;
        for (index, stage) in ["vert", "frag"].into_iter().enumerate() {
            let base = format!("picture.{stage}");
            check(
                "spirv-val",
                &["--target-env", "vulkan1.0", &format!("{base}.spv")],
                &dir,
            )?;
            check(
                "glslang",
                &[
                    "--auto-map-locations",
                    "--auto-map-bindings",
                    "-G",
                    "-S",
                    stage,
                    &base,
                    "-o",
                    output,
                ],
                &dir,
            )?;
            check("spirv-val", &["--target-env", "opengl4.5", output], &dir)?;
            let hlsl = spec["stages"][index]["shaders"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["target"] == "d3d")
                .unwrap();
            let entry = hlsl["entry"].as_str().unwrap();
            check(
                "glslang",
                &[
                    "-D",
                    "-S",
                    stage,
                    "-V",
                    "-e",
                    entry,
                    &format!("{base}.hlsl"),
                    "-o",
                    output,
                ],
                &dir,
            )?;
            if std::env::var_os("FFGPU_DXC").is_some() {
                let file = hlsl["binary"]
                    .as_str()
                    .context("rebuild fixtures with FFGPU_DXC")?;
                ensure!(
                    fs::read(dir.join(file))?.starts_with(b"DXBC"),
                    "missing DXIL"
                );
            }
        }
        pairs += 1;
    }
    ensure!(pairs > 0, "no render fixtures");
    println!("{pairs} external render shader pairs passed");
    fs::remove_dir_all(temp)?;
    Ok(())
}
