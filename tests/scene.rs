#![cfg(feature = "native")]
use anyhow::{Context, Result, ensure};
use ffgpu::{
    Backend, Options, Target, Tune,
    scene::{NativeScene, Scene},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const CASES: &[&str] = &[
    "ball",
    "depth",
    "shaders",
    "wave",
    "vase",
    "boat",
    "tiles",
    "transparency",
    "paint",
    "studio",
    "no-depth",
    "clip",
    "functions",
    "cutout",
];

fn scene(src: &str) -> Result<Scene> {
    Scene::compile(src, Path::new("examples"), 131, 97)
}

fn fixture(name: &str) -> Result<Scene> {
    let (w, h) = (321, 197);
    let custom = |src: &str| Scene::compile(src, Path::new("examples"), w, h);
    let mut s = match name {
        "no-depth" => custom(
            &fs::read_to_string("examples/depth.ff")?.replace("depth(true)", "depth(false)"),
        )?,
        "clip" => custom(
            "camera([0,0,2],near=.65,far=7); draw(triangle([-3,-1,1.91],[1,-1,0],[0,2,-.5]), fragment=[uv,.65])",
        )?,
        "cutout" => custom(
            r#"
            background(rgb8(17, 28, 45))
            tile=material(texture="models/pattern.png", rough=.42, unlit=true)
            draw(cube(1.4,.11),tile,discard=sin(uv.x*31.415)<-.3)
            draw(cube(),material([.1,.2,.8],alpha=.35),scale=1.13)
        "#,
        )?,
        "functions" => custom(
            r#"
            camera([0,0,3.5],ortho=2.6)
            a = normalize(cross(normal, [1,1,.5]))
            b = reflect(-view,normal)
            c = distance(a,b)
            wave = sin(uv.x*2.7)+cos(uv.y*3.2)+tan(time*.1)
            t = mix(.34,.82,step(.5,fract(c*3)))
            s = max(.01,exp(log(abs(wave)+.05)))
            m = saturate((ceil(uv)+floor(uv)-.5)*.36 + sign(uv-.5)*.15)
            test = where(uv >= .5, m, 1-m)
            v3 = [test, sqrt(s)*t]
            light = clamp(v3 + smoothstep(.5,1,c)*.1 + (uv.x < .33)*.12, 0, 1)
            draw(sphere(),fragment=[light,1])
        "#,
        )?,
        _ => Scene::load(&PathBuf::from("examples").join(format!("{name}.ff")), w, h)?,
    };
    s.set_time(0.36)?;
    Ok(s)
}

#[test]
fn scene_export_and_cpu_reference() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("ffgpu-scenes-{}", std::process::id()));
    packages(&dir, false)?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

fn packages(root: &Path, write: bool) -> Result<()> {
    for &name in CASES {
        let scene = fixture(name).with_context(|| name)?;
        let dir = root.join(name);
        let dxc = if write {
            std::env::var_os("FFGPU_DXC").map(PathBuf::from)
        } else {
            None
        };
        let spec = scene
            .export_with_variants(&dir, &Target::ALL, dxc.as_deref(), true)
            .with_context(|| name)?;
        assert_eq!(spec["kind"], "scene");
        assert_eq!(spec["animated"], scene.uses_time());
        if matches!(name, "paint" | "wave" | "studio") {
            assert_eq!(spec["animated"], name != "studio");
        }
        if dxc.is_some() {
            for file in ["scene.dx12", "generic.dx12"] {
                let rows = fs::read_to_string(dir.join(file))?;
                let textures = spec["textures"].as_array().unwrap().len();
                assert_eq!(rows.lines().count(), 1 + textures + scene.info().draws);
                for row in rows.lines().skip(1 + textures) {
                    let fields: Vec<_> = row.split_ascii_whitespace().collect();
                    assert_eq!(fields.len(), 13);
                    assert!(
                        fields[..2]
                            .iter()
                            .all(|f| f.ends_with(".dxil") && dir.join(f).is_file())
                    );
                }
            }
        }
        assert_eq!(spec["depth"]["format"], "depth32float");
        assert_eq!(spec["geometry"]["stride"], 64);
        let programs = spec["programs"].as_array().unwrap();
        assert_eq!(programs.len(), scene.info().shader_pairs);
        for program in programs {
            let stages = program["stages"].as_array().unwrap();
            assert_eq!(stages.len(), 2);
            for stage in stages {
                let shaders = stage["shaders"].as_array().unwrap();
                assert_eq!(shaders.len(), 5);
                for item in shaders {
                    let data = fs::read(dir.join(item["file"].as_str().unwrap()))?;
                    assert!(!data.is_empty());
                    match item["target"].as_str().unwrap() {
                        "opengl" => assert!(data.starts_with(b"#version 410")),
                        "vulkan" => assert_eq!(&data[..4], &[3, 2, 35, 7]),
                        "d3d" if dxc.is_some() => assert!(
                            fs::read(dir.join(item["binary"].as_str().unwrap()))?
                                .starts_with(b"DXBC")
                        ),
                        _ => {}
                    }
                }
            }
        }
        for draw in spec["draws"].as_array().unwrap() {
            assert_eq!(
                fs::metadata(dir.join(draw["uniform"].as_str().unwrap()))?.len(),
                560
            );
        }
        if name == "tiles" {
            assert_eq!(spec["meshes"].as_array().unwrap().len(), 1);
            assert_eq!(spec["textures"].as_array().unwrap().len(), 3);
            assert_eq!(spec["draws"][0]["textures"].as_array().unwrap().len(), 5);
        }
        if name == "boat" {
            assert_eq!(spec["meshes"].as_array().unwrap().len(), 4);
        }
        let frame = scene.render_cpu();
        assert!(
            frame
                .color
                .pixels()
                .any(|p| p != frame.color.get_pixel(0, 0)),
            "empty scene {name}"
        );
        assert!(frame.depth.iter().all(|&d| (0.0..=1.).contains(&d)));
        if write {
            fs::write(dir.join("expected.rgba"), frame.color.as_raw())?;
            fs::write(
                dir.join("expected.depth"),
                bytemuck::cast_slice(&frame.depth),
            )?;
        }
    }
    Ok(())
}
#[test]
#[ignore = "generates complete cross-backend packages for independent hosts"]
fn write_scene_fixtures() -> Result<()> {
    packages(Path::new("out/scene-fixtures"), true)
}

fn selected_backend() -> Result<Backend> {
    Ok(match std::env::var("FFGPU_TEST_BACKEND").as_deref() {
        Ok("metal") => Backend::Metal,
        Ok("vulkan") => Backend::Vulkan,
        Ok("opengl") => Backend::Opengl,
        Ok("d3d") => Backend::D3d,
        Err(_) => Backend::Auto,
        _ => anyhow::bail!("unknown FFGPU_TEST_BACKEND"),
    })
}
#[test]
#[ignore = "requires requested backend and hardware access"]
fn graphics_device() -> Result<()> {
    let backend = selected_backend()?;
    for &name in CASES {
        let mut scene = fixture(name)?;
        let opt = Options {
            tune: Tune::Refresh,
            verify: true,
            samples: 5,
            cache: None,
        };
        let mut gpu = NativeScene::new_with_options(&scene, backend, &opt).with_context(|| name)?;
        ensure!(
            gpu.report.rejected.is_empty(),
            "{name} {:?}",
            gpu.report.rejected
        );
        if matches!(name, "ball" | "wave" | "tiles" | "studio" | "paint") {
            assert_eq!(gpu.report.trials.len(), 2);
        }
        let cpu = scene.render_cpu();
        let frame = gpu.run()?;
        let diff = frame.compare(&cpu)?;
        if name == "functions" {
            let others = frame
                .color
                .enumerate_pixels()
                .filter(|(x, y, p)| {
                    let q = cpu.color.get_pixel(*x, *y);
                    *x != 160 && *y != 98 && (0..4).any(|k| p[k].abs_diff(q[k]) > 3)
                })
                .count();
            eprintln!("functions differences off center axes {others}");
        }
        eprintln!("{} {name} {diff:?}", gpu.backend);
        ensure!(diff.passes(), "{name} {diff:?}");
        if matches!(name, "wave" | "transparency" | "paint" | "tiles") {
            scene.set_time(1.35)?;
            gpu.set_time(1.35)?;
            let eye = [-1.26, 0.7, 3.8];
            scene.set_camera(eye, [0.; 3])?;
            gpu.set_camera(eye, [0.; 3])?;
            let updated = gpu.run()?;
            assert_ne!(updated.color, frame.color);
            let diff = updated.compare(&scene.render_cpu())?;
            ensure!(diff.passes(), "after camera change {name} {diff:?}");
        }
    }
    Ok(())
}

#[test]
fn one_line_and_model_shorthand() -> Result<()> {
    let simple = scene("draw(sphere())")?;
    assert!(simple.info().depth);
    assert_eq!(simple.info().lights, 1);
    assert_eq!(simple.info().draws, 1);
    let frame = simple.render_cpu();
    assert!(frame.depth[48 * 131 + 65] < 1.);
    assert_eq!(frame.depth[0], 1.);
    for asset in ["vase.glb", "tiles.gltf", "skiff.obj"] {
        let path = format!("models/{asset}");
        let a = scene(&format!("draw(\"{path}\")"))?;
        let b = Scene::load(&Path::new("examples").join(&path), 131, 97)?;
        let c = scene(&format!("draw(model(\"{path}\",fit=2))"))?;
        assert_eq!(a.render_cpu().color, b.render_cpu().color);
        assert_eq!(a.render_cpu().depth, c.render_cpu().depth);
        assert!(a.info().triangles > 0);
    }
    Ok(())
}

#[test]
fn depth_order_writes_cutout_and_blending() -> Result<()> {
    let on = fixture("depth")?.render_cpu();
    let off = fixture("no-depth")?.render_cpu();
    let i = 98 * 321 + 160;
    assert_eq!(on.color.get_pixel(160, 98).0, [249, 82, 46, 255]);
    assert!(on.depth[i] < 1.);
    assert_eq!(off.color.get_pixel(160, 98).0, [47, 143, 252, 255]);
    assert!(off.depth.iter().all(|&d| d == 1.));
    let src = r#"
        front=triangle([-.9,-.9,.2],[.9,-.9,.2],[0,.9,.2])
        back=triangle([-.9,-.9,.7],[.9,-.9,.7],[0,.9,.7])
        vertex=[position,1]
        draw(front,fragment=[1,0,0],write_depth=false)
        draw(back,fragment=[0,0,1])
    "#;
    let f = scene(src)?.render_cpu();
    let center = 48 * 131 + 65;
    assert_eq!(f.color.get_pixel(65, 48).0, [0, 0, 255, 255]);
    assert!((f.depth[center] - 0.7).abs() < 1e-5);
    let f = scene(&src.replace("write_depth=false", "discard=1"))?.render_cpu();
    assert_eq!(f.color.get_pixel(65, 48).0, [0, 0, 255, 255]);
    let blended = scene(
        r#"
        camera([0,0,4])
        rect=plane(2)
        draw(rect,material([0,1,0],alpha=.5,unlit=true),rotate=[90,0,0],at=[0,0,.1])
        draw(rect,material([1,0,0],alpha=.5,unlit=true),rotate=[90,0,0])
        background(0)
    "#,
    )?
    .render_cpu();
    assert_eq!(blended.color.get_pixel(65, 48).0, [64, 128, 0, 255]);
    assert!(blended.depth.iter().all(|&z| z == 1.));
    Ok(())
}

#[test]
fn geometry_types_lighting_and_stage_inputs() -> Result<()> {
    let s = scene(
        r#"
        polished = material(rgb8(175, 102, 30), metal=.68,rough=.22)
        shape = cube(1,.12)
        draw(shape,polished,scale=[.6,1.1,.7])
        draw(shape,polished,at=[1.3,0,0])
        draw(cone(), [0,1,0], at=[-1,0,0])
        draw(cylinder(), [0,0,1])
        draw(torus(), [1,1,1], rotate=[0,90,0])
        draw(plane(4,8),at=[0,-1,0])
        draw(sphere(.45),at=[0,1,0])
    "#,
    )?;
    s.check()?;
    assert_eq!(s.info().draws, 7);
    assert_eq!(s.info().shader_pairs, 1);
    assert!(s.info().folded > 0);
    let surface = "camera([0,0,4]);ambient(0);draw(sphere(),[.6,.6,.6])";
    let bright = scene(&format!("{surface};point([0,0,2],4)"))?.render_cpu();
    let dark = scene(&format!("{surface};point([0,0,-2],4)"))?.render_cpu();
    assert!(bright.color.get_pixel(65, 48).0[0] > dark.color.get_pixel(65, 48).0[0] + 80);
    let s = scene(
        r#"
        vertex = project(position)
        a = sin(y + time) + sin(y + time)
        fragment = [varying.xy, depth, 1]
        draw(sphere(), normal=normalize(normal), varying=[uv,a])
    "#,
    )?;
    s.check()?;
    assert!(s.info().common > 0);
    assert_eq!(s.info().custom_vertices, 1);
    assert_eq!(s.info().custom_fragments, 1);
    let f = s.render_cpu();
    assert!((f.color.get_pixel(65, 48).0[2] as f32 / 255. - f.depth[48 * 131 + 65]).abs() < 0.002);
    Ok(())
}

#[test]
fn input_diagnostics_and_limits() {
    for src in [
        "",
        "draw()",
        "draw([])",
        "draw(sphere(0))",
        "draw(cube(1,.6))",
        "draw(triangle([0,0,0],[0,1,0],[0,2,0]))",
        "draw(sphere(1,4.5))",
        "draw(sphere(),scale=[0,1,1])",
        "camera([0,0,0]);draw(sphere())",
        "camera(near=2, far=2); draw(sphere())",
        "sun([0,0,0]);draw(plane())",
        "draw(sphere(),material(rough=1.1))",
        "draw(sphere(),[1,0,0,2])",
        "draw(sphere(),vertex=world)",
        "draw(sphere(),vertex=shaded)",
        "draw(sphere(),vertex=sample(uv))",
        "draw(sphere(),fragment=project(position))",
        "draw(sphere(),fragment=sample(uv))",
        "draw(sphere(),fragment=varying)",
        "draw(sphere(),vertex=uv)",
        "draw(sphere(),fragment=uv)",
        "draw(sphere(),fragment=color.q)",
        "draw(sphere(),fragment=uv.z)",
        "draw(sphere(),discard=uv)",
        "draw(sphere(),fragment=[position,uv])",
        "draw(sphere(),fragment=normal/0)",
        "draw(sphere(),at=[time,0,0])",
        "draw(sphere(),bogus=true)",
        "draw(sphere(),at=[0,0,0],1)",
        "draw(sphere(),fragment=normal.)",
        "draw(sphere(),fragment=normal.",
        "draw(\"oops)",
        "draw(model(\"missing.glb\"))",
        "draw(\"models/glaze.ff\")",
        "draw(sphere(),fragment=vec3())",
        "draw(sphere(),vertex=1e9999)",
        "vertex=1;vertex=2",
        "draw(sphere(), discard=uv.x < uv.y < 1)",
        "draw(sphere(), at=[0,0,0],at=[1,1,1])",
    ] {
        let result = std::panic::catch_unwind(|| scene(src));
        assert!(
            matches!(result, Ok(Err(_))),
            "bad input accepted or panicked {src}"
        );
    }
    assert!(scene(&format!("{}draw(sphere())", "sun();".repeat(9))).is_err());
    assert!(Scene::compile("draw(sphere())", Path::new("."), 0, 4).is_err());
    assert!(Scene::compile("draw(sphere())", Path::new("."), 16384, 8193).is_ok());
    assert!(Scene::compile("draw(sphere())", Path::new("."), 16385, 4).is_err());
    let mut s = scene("draw(cube())").unwrap();
    assert!(s.set_time(f32::INFINITY).is_err());
    assert!(s.set_camera([0.; 3], [0.; 3]).is_err());
    assert!(s.set_camera([f32::NAN, 1., 1.], [0.; 3]).is_err());
    assert!(s.render_cpu().depth.iter().any(|&v| v < 1.));
}

#[test]
fn command_line_color_depth_and_abi() -> Result<()> {
    let root = std::env::temp_dir().join(format!("ffgpu-scene-cli-{}", std::process::id()));
    fs::create_dir_all(&root)?;
    let png = root.join("frame.png");
    let depth = root.join("z.png");
    let raw = root.join("z.f32");
    let cli = || Command::new(env!("CARGO_BIN_EXE_ffgpu"));
    let run = cli()
        .args([
            "scene",
            "examples/models/tiles.gltf",
            "--device",
            "cpu",
            "--size",
            "83x57",
            "--json",
            "-o",
        ])
        .arg(&png)
        .arg("--depth-out")
        .arg(&depth)
        .arg("--depth-raw")
        .arg(&raw)
        .output()?;
    ensure!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&run.stdout)?;
    assert_eq!(data["stats"]["draws"], 2);
    assert_eq!(image::image_dimensions(&png)?, (83, 57));
    assert_eq!(image::image_dimensions(&depth)?, (83, 57));
    let z = fs::read(raw)?;
    assert_eq!(z.len(), 83 * 57 * 4);
    assert!(
        z.as_chunks::<4>()
            .0
            .iter()
            .any(|p| f32::from_le_bytes(*p) < 1.)
    );
    let check = cli()
        .args(["check", "examples/studio.ff", "--scene", "--json"])
        .output()?;
    assert!(check.status.success());
    let stats: serde_json::Value = serde_json::from_slice(&check.stdout)?;
    assert_eq!(stats["targets"].as_array().unwrap().len(), 5);
    let built = cli()
        .args([
            "build",
            "examples/tiles.ff",
            "--scene",
            "--variants",
            "--time",
            "1.5",
            "-t",
            "webgpu,vulkan",
            "-o",
        ])
        .arg(&root)
        .output()?;
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let package: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("manifest.json"))?)?;
    assert_eq!(package["time"], 1.5);
    let programs = &package["programs"][0];
    assert_eq!(
        programs["generic"]["stages"][0]["shaders"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let code = fs::read_to_string(root.join("program0.frag.wgsl"))?;
    assert!(code.contains("let next_texel") && !code.contains("/*lights*/"));
    let generic = fs::read_to_string(root.join("program0.generic.frag.wgsl"))?;
    assert!(generic.contains(" % dims") && generic.contains("u32(cfg.ambient.w)"));
    let u = fs::read(root.join("draw0.uniform"))?;
    assert_eq!(f32::from_le_bytes(u[204..208].try_into()?), 1.5);
    for args in [
        vec![
            "scene",
            "--device",
            "cpu",
            "--verify",
            "-e",
            "draw(sphere())",
        ],
        vec![
            "scene",
            "--device",
            "cpu",
            "-e",
            "draw(sphere())",
            "--depth-out",
            "a.png",
            "-o",
            "a.png",
        ],
        vec!["check", "examples/wave.ff", "--render", "--scene"],
        vec!["build", "examples/ball.ff", "--scene", "--data", "{}"],
        vec!["check", "examples/wave.ff", "--size", "0x22"],
    ] {
        assert!(!cli().args(args).output()?.status.success());
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn obj_uv_indices_mtl_and_malformed_imports() -> Result<()> {
    let root = std::env::temp_dir().join(format!("ffgpu-import-{}", std::process::id()));
    fs::create_dir_all(&root)?;
    let path = root.join("mesh.obj");
    fs::write(
        root.join("surface.mtl"),
        "newmtl coat\nKd .4 .2 .1\nPm .66\nPr .36\nmap_Kd tex.png\n",
    )?;
    fs::copy("examples/models/pattern.png", root.join("tex.png"))?;
    let vertices = "v -1 -.5 0\nv 1 -.5 0\nv 1 .5 0\nv -1 .5 0\n";
    fs::write(
        &path,
        format!(
            "mtllib surface.mtl\nusemtl coat\n{vertices}vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf -4/1 -3/2 -2/3 -1/4\n"
        ),
    )?;
    let s = Scene::load(&path, 64, 64)?;
    assert_eq!(s.info().triangles, 2);
    assert_eq!(s.info().textures, 1);
    for bad in [
        "f 0 2 3",
        "f -7 1 3",
        "f 1 2",
        "f 1/1 2/2 3/3",
        "mtllib ../x.mtl",
        "f 1//0 2 3",
        "f 1 2 99",
    ] {
        fs::write(&path, format!("{vertices}{bad}"))?;
        assert!(Scene::load(&path, 64, 64).is_err(), "{bad}");
    }
    let mut spec: serde_json::Value =
        serde_json::from_slice(&fs::read("examples/models/tiles.gltf")?)?;
    let bad = root.join("broken.gltf");
    spec["buffers"][0]["uri"] = serde_json::json!("https://example.invalid/model.bin");
    fs::write(&bad, serde_json::to_vec(&spec)?)?;
    assert!(format!("{:#}", Scene::load(&bad, 16, 16).unwrap_err()).contains("relative paths"));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
#[ignore = "needs a GPU, validates both candidates, cache keys and invalidation"]
fn graphics_device_cache() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("ffgpu-scene-cache-{}", std::process::id()));
    let backend = selected_backend()?;
    let mut opt = Options {
        tune: Tune::Auto,
        cache: Some(dir.clone()),
        verify: true,
        samples: 3,
    };
    let mut s = Scene::load(Path::new("examples/tiles.ff"), 467, 279)?;
    let prepare = |s: &Scene, o: &Options| NativeScene::new_with_options(s, backend, o);
    let a = prepare(&s, &opt)?;
    assert_eq!(a.report.source, "measured_cpu_checked");
    assert!(a.verification.as_ref().unwrap().passes());
    assert_eq!(a.report.trials.len(), 2);
    assert!(a.report.rejected.is_empty());
    let fastest = a
        .report
        .trials
        .iter()
        .min_by(|a, b| a.timing.median_us.total_cmp(&b.timing.median_us))
        .unwrap();
    assert_eq!(a.report.selected, fastest.name);
    let cache = fs::read_dir(&dir)?.next().unwrap()?.path();
    s.set_time(3.)?;
    let b = prepare(&s, &opt)?;
    assert_eq!(b.report.source, "cache");
    assert_eq!(b.report.selected, a.report.selected);
    fs::write(cache, b"\"unknown\"")?;
    assert_eq!(prepare(&s, &opt)?.report.source, "measured_cpu_checked");
    s.set_camera([1.8, 1., 3.], [0.; 3])?;
    assert_eq!(prepare(&s, &opt)?.report.source, "measured_cpu_checked");
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    opt.tune = Tune::Baseline;
    assert_eq!(prepare(&s, &opt)?.report.selected, "generic");
    opt.tune = Tune::Off;
    assert_eq!(prepare(&s, &opt)?.report.selected, "specialized");
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
#[ignore = "requires a wgpu graphics device"]
fn resident_postprocessing() -> Result<()> {
    use ffgpu::{
        Gpu,
        render::{Picture, max_error},
    };
    let gpu = Gpu::open(selected_backend()?)?;
    let mut scene = gpu.prepare_scene(&fixture("paint")?)?;
    let filter = Picture::compile(include_str!("../examples/ink.ff"), 321, 197)?;
    ensure!(gpu.prepare_render_textures(&filter, &[]).is_err());
    ensure!(
        gpu.prepare_render_textures(&filter, &[scene.depth()])
            .is_err()
    );
    let mut ink = gpu.prepare_render_textures(&filter, &[scene.color()])?;
    let small = Picture::compile("mix(image, image2, .35)", 127, 71)?;
    let combined = gpu.prepare_render_textures(&small, &[scene.color(), ink.color()])?;

    let mut previous = None;
    for time in [0.0, 1.2] {
        scene.set_time(time)?;
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        scene.encode(&mut encoder);
        ink.encode(&mut encoder);
        combined.encode(&mut encoder);
        gpu.queue().submit([encoder.finish()]);
        let pixels = combined.read()?;
        let outlines = ink.read()?;
        let frame = scene.run()?;
        ensure!(ink.upload(std::slice::from_ref(&frame.color)).is_err());
        let expected = filter.render_cpu(std::slice::from_ref(&frame.color))?;
        let difference = max_error(&outlines, &expected)?;
        ensure!(difference <= 2, "resident filter error {difference}");
        let recomputed = gpu
            .prepare_render(&filter, std::slice::from_ref(&frame.color))?
            .run()?;
        ensure!(max_error(&outlines, &recomputed)? <= 1);
        let expected = small.render_cpu(&[frame.color, outlines])?;
        ensure!(max_error(&pixels, &expected)? <= 2);
        ensure!(previous.as_ref() != Some(&pixels));
        previous = Some(pixels);
    }
    Ok(())
}

#[test]
fn documented_scenes_compile_for_every_target() -> Result<()> {
    let mut checked = 0;
    for doc in [
        include_str!("../README.md"),
        include_str!("../docs/scene.md"),
    ] {
        for section in doc.split("```ff\n").skip(1) {
            let source = section.split_once("```").context("unfinished example")?.0;
            if source.contains("draw(") {
                let example = scene(source).with_context(|| source)?;
                example.check().with_context(|| source)?;
                checked += 1;
            }
        }
    }
    ensure!(checked >= 7);
    Ok(())
}

#[test]
fn standalone_viewer_includes_models_programs_and_safe_source() -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::read::GzDecoder;
    use serde_json::Value;
    let dir = tempfile::tempdir()?;
    let out = dir.path().join("one file.html");
    let file = dir.path().join("café.ff");
    let source = "# </script><script>untrusted()</script>\nvertex=position+normal*.05*sin(time)\ndraw(sphere())";
    fs::write(&file, source)?;
    let run = |input: &Path, dest: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ffgpu"))
            .arg("view")
            .arg(input)
            .args([
                "examples/models/tiles.gltf",
                "--time",
                ".75",
                "--size",
                "103x71",
                "-o",
            ])
            .arg(dest)
            .output()
    };
    let result = run(&file, &out)?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let html = fs::read_to_string(&out)?;
    assert_eq!(html.matches("</script>").count(), 1);
    let (_, body) = html
        .split_once("const bundle = ")
        .context("missing bundle")?;
    let data: Value = serde_json::from_str(body.split_once(";\n").context("missing data")?.0)?;
    assert_eq!(data["items"][0]["source"], source);
    assert_eq!(data["items"][0]["animated"], true);
    assert_eq!(data["items"][1]["animated"], false);
    assert_eq!(data["items"][1]["source"], "draw(\"tiles.gltf\")\n");
    assert_eq!(data["items"][0]["time"], 0.75);
    for item in data["items"].as_array().unwrap() {
        for mode in ["color", "depth", "ink"] {
            let base64 = item[mode]
                .as_str()
                .unwrap()
                .strip_prefix("data:image/png;base64,")
                .unwrap();
            let image = image::load_from_memory(&STANDARD.decode(base64)?)?;
            assert_eq!([image.width(), image.height()], [103, 71]);
        }
        let compressed = STANDARD.decode(item["archive"].as_str().unwrap())?;
        let files: Value = serde_json::from_reader(GzDecoder::new(&compressed[..]))?;
        let unpack = |name: &str| STANDARD.decode(files[name].as_str().unwrap());
        let spec: Value = serde_json::from_slice(&unpack("manifest.json")?)?;
        assert_eq!(spec["stats"], item["stats"]);
        assert_eq!(spec["targets"], serde_json::json!(["webgpu"]));
        assert_eq!(spec["time"], 0.75);
        for mesh in spec["meshes"].as_array().unwrap() {
            assert_eq!(
                unpack(mesh["vertices"].as_str().unwrap())?.len() as u64,
                mesh["vertex_count"].as_u64().unwrap() * 64
            );
            assert_eq!(
                unpack(mesh["indices"].as_str().unwrap())?.len() as u64,
                mesh["index_count"].as_u64().unwrap() * 4
            );
        }
        for tex in spec["textures"].as_array().unwrap() {
            assert_eq!(
                unpack(tex["file"].as_str().unwrap())?.len() as u64,
                tex["width"].as_u64().unwrap() * tex["height"].as_u64().unwrap() * 4
            );
        }
        for d in spec["draws"].as_array().unwrap() {
            assert_eq!(unpack(d["uniform"].as_str().unwrap())?.len(), 560);
        }
        for program in spec["programs"].as_array().unwrap() {
            for p in [program, &program["generic"]]
                .iter()
                .filter(|v| !v.is_null())
            {
                for stage in p["stages"].as_array().unwrap() {
                    let code = unpack(stage["shaders"][0]["file"].as_str().unwrap())?;
                    assert!(std::str::from_utf8(&code)?.contains("fn main"));
                }
            }
        }
    }
    fs::write(&file, "draw(bad_geometry)")?;
    assert!(!run(&file, &out)?.status.success());
    assert_eq!(fs::read_to_string(&out)?, html);
    assert!(!run(&file, &dir.path().join("bad.png"))?.status.success());
    Ok(())
}
