use ffgpu::{Backend, Gpu, Options, compile, parse_data, plan};

fn main() -> anyhow::Result<()> {
    let (shapes, data) = parse_data(r#"{"x":[-3,0,2,4]}"#)?;
    let graph = compile("relu(x*2 + 1)", &shapes)?;
    let gpu = Gpu::open(Backend::Auto)?;
    let mut session = gpu.prepare(&plan(&graph)?, &data, &Options::default())?;
    let first = session.run()?;
    assert_eq!(first, [0., 1., 5., 9.]);
    session.write("x", &[1., -2., 3., -4.])?;
    let next = session.run()?;
    assert_eq!(next, [3., 0., 7., 0.]);
    println!("{first:?} → {next:?}");
    Ok(())
}
