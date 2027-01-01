//! Run and export the same programs. The direct path needs no platform headers.
use anyhow::Result;
use ffgpu::{Compiler, Export, Inputs, Program, Runtime, Target};

fn main() -> Result<()> {
    let gpu = Runtime::new()?;
    println!("{}", gpu.device());

    let op = Program::load("examples/affine.ff")?;
    let mut job = gpu.prepare(&op, Inputs::vector("x", [-3., -1., 0., 2., 5.]))?;
    assert_eq!(job.run()?.values()?, &[0., 0., 1., 5., 11.]);
    job.write("x", &[1., 2., 3., 4., 5.])?;
    assert_eq!(job.run()?.values()?, &[3., 5., 7., 9., 11.]);

    let compiler = Compiler {
        size: Some([640, 360]),
        ..Default::default()
    };
    let program = compiler.load("examples/ball.ff")?;
    let mut scene = gpu.prepare(&program, Inputs::None)?;
    let frame = scene.run()?;
    frame.save_png("out/direct-example/ball.png")?;
    scene.filter("gray(image)")?;
    scene.run()?.save_png("out/direct-example/gray.png")?;

    // The compiler supports both in-memory and on-disk packages without any GPU.
    let package = Export::new(&[Target::Metal, Target::Vulkan])
        .with_cpp("affine")
        .emit(&op)?;
    println!("{}", package.manifest);
    program.export("out/direct-example/ball", &Target::ALL)?;
    Ok(())
}
