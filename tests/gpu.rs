#![cfg(feature = "native")]
use anyhow::{Context, Result};
use ffgpu::*;

#[test]
#[ignore = "requires a physical compute adapter"]
fn gpu_variants() -> Result<()> {
    let gpu = adapter()?;
    println!("{} / {} / {}", gpu.name, gpu.backend, gpu.timer());
    for src in [
        "x=input(13,7); dx=shift(x,1,-1)-x; where(dx>0,clamp(dx,0,1),0)",
        "x=input(64); where(x<=0,-x,x)",
        "x=input(16,16);v=x@x;where(v>0,v,-v)",
        "x=input(3,137);softmax(x)",
        "x=input(3,513);softmax(x)",
        include_str!("../examples/hello.ff"),
        "relu(2 * arange(1025) + 1)",
        "x=input(256);y=input();relu(x*y+1)",
        "x=input(23,21); w=input(21,28); b=input(28); relu(x@w+b)",
        "x=input(17,19); w=input(19,27); x@w",
        "x=input(32,64); w=input(64,32); x@w",
        "x=input(1,7);w=input(7,4);softmax(x@w)",
        "x=input(21,57);softmax(x*2)-1",
        "x=input(41,513);c=x-rowmean(x);c/sqrt(rowmean(c*c)+1e-5)",
        "x=input(129,3); rowmax(x)",
        "x=input(100003);y=input(100003);sum(x*y)",
        "x=input(7,1,3);y=input(2,1);sigmoid(x+y)",
        "x=input(3,2);transpose(x)",
        "x=input(64);exp(x)+sin(x)-cos(x)+tanh(x)+sqrt(abs(x))",
        "max(-arange(8193)-1)",
        "x=input(5,3);x",
        "3.5",
        include_str!("../examples/attention.ff"),
    ] {
        let g = compile(src, &Shapes::new())?;
        let p = plan(&g)?;
        let data = demo_data(&g);
        let opts = Options {
            tune: Tune::Refresh,
            cache: None,
            verify: true,
            samples: 3,
        };
        let mut session = gpu
            .prepare(&p, &data, &opts)
            .with_context(|| src.to_owned())?;
        for (s, r) in p.stages.iter().zip(session.reports()) {
            assert!(r.rejected.is_empty(), "{src}: {:?}", r.rejected);
            assert_eq!(r.trials.len(), s.candidates(&g).len());
        }
        let expected = cpu(&g, &data)?;
        compare(&session.run()?, &expected).with_context(|| src.to_owned())?;
        compare(&session.run()?, &expected)?;
        println!("passed {src}");
    }
    Ok(())
}

#[test]
#[ignore = "requires a physical compute adapter"]
fn cache_and_updates() -> Result<()> {
    let gpu = adapter()?;
    let dir = std::env::temp_dir().join(format!("ffgpu-cache-{}", std::process::id()));
    let options = Options {
        tune: Tune::Auto,
        cache: Some(dir.clone()),
        verify: true,
        samples: 3,
    };
    let g = compile("x=input(65536); relu(x*3+1)", &Shapes::new())?;
    let p = plan(&g)?;
    let data = demo_data(&g);
    let first = gpu.prepare(&p, &data, &options)?;
    let r = &first.reports()[0];
    assert_eq!(r.source, "measured_cpu_checked");
    let winner = first
        .comparison()
        .trials
        .iter()
        .min_by(|x, y| x.timing.median_us.total_cmp(&y.timing.median_us))
        .unwrap();
    assert_eq!(r.selected, winner.schedules[0]);
    let mut again = gpu.prepare(&p, &data, &options)?;
    assert_eq!(again.reports()[0].source, "cache");
    assert_eq!(again.schedules(), first.schedules());
    assert!(again.write("x", &[0.]).is_err());
    assert!(again.write("missing", &[0.]).is_err());
    again.write("x", &vec![2.; 65536])?;
    assert_eq!(again.run()?, vec![7.; 65536]);
    let path = std::fs::read_dir(&dir)?.next().unwrap()?.path();
    std::fs::write(&path, "not-a-candidate")?;
    let repaired = gpu.prepare(&p, &data, &options)?;
    assert_eq!(repaired.reports()[0].source, "measured_cpu_checked");
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&std::fs::read_to_string(&path)?)?[0],
        repaired.reports()[0].selected
    );
    let g2 = compile("x=input(65537); relu(x*3+1)", &Shapes::new())?;
    let other = gpu.prepare(&plan(&g2)?, &demo_data(&g2), &options)?;
    assert_eq!(other.reports()[0].source, "measured_cpu_checked");
    assert_eq!(std::fs::read_dir(&dir)?.count(), 2);
    let g3 = compile("x=input(256,256); relu(x*3+1)", &Shapes::new())?;
    let same_size = gpu.prepare(&plan(&g3)?, &demo_data(&g3), &options)?;
    assert_eq!(same_size.reports()[0].source, "measured_cpu_checked");
    assert_eq!(std::fs::read_dir(&dir)?.count(), 3);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

fn adapter() -> Result<Gpu> {
    use clap::ValueEnum;
    let name = std::env::var("FFGPU_TEST_BACKEND").unwrap_or_else(|_| "auto".to_owned());
    Gpu::open(Backend::from_str(&name, true).map_err(|e| anyhow::anyhow!(e))?)
}
