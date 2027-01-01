//! Render an indexed 3D scene and a 2D ink pass without reading the intermediate image.
use ffgpu::{Backend, Gpu, render::Picture, scene::Scene};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let gpu = Gpu::open(Backend::Auto)?;
    let mut model = Scene::load(Path::new("examples/studio.ff"), 1440, 864)?;
    model.set_aa(4)?;
    let scene = gpu.prepare_scene(&model)?;
    let effect = Picture::compile(include_str!("ink.ff"), 1440, 864)?;
    let ink = gpu.prepare_render_textures(&effect, &[scene.color()])?;

    let mut encoder = gpu.device().create_command_encoder(&Default::default());
    scene.encode(&mut encoder);
    ink.encode(&mut encoder);
    gpu.queue().submit([encoder.finish()]);

    std::fs::create_dir_all("out")?;
    ink.read()?.save("out/studio-ink.png")?;
    println!("{} / {}  out/studio-ink.png", gpu.backend, gpu.name);
    Ok(())
}
