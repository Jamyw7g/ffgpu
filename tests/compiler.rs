use anyhow::Result;
use ffgpu::*;

fn eval(s: &str) -> Result<Vec<f32>> {
    let g = compile(s, &Shapes::new())?;
    cpu(&g, &Data::new())
}

#[test]
fn semantics() -> Result<()> {
    assert_eq!(
        eval(include_str!("../examples/hello.ff"))?,
        [0., 0., 1., 5., 11.]
    );
    assert_eq!(
        eval("a=[[1,2],[3,4]]; a @ transpose(a) + [1,2]")?,
        [6., 13., 12., 27.]
    );
    assert_eq!(
        eval("x=reshape(arange(6),2,3); x - rowmean(x)")?,
        [-1., 0., 1., -1., 0., 1.]
    );
    assert_eq!(
        eval("café=[[2],[4]]; café * [1,2,3]")?,
        [2., 4., 6., 4., 8., 12.]
    );
    assert_eq!(eval("mean(arange(4097))")?, [2048.]);
    assert_eq!(eval("max(-arange(8193)-1)")?, [-1.]);
    assert_eq!(eval("1 + 2 * 4 / -2")?, [-3.]);
    compare(
        &eval("softmax([[1000,1000],[-5000,-5001]])")?,
        &[0.5, 0.5, 0.7310586, 0.2689414],
    )?;
    Ok(())
}

#[test]
fn diagnostics() {
    for src in [
        "",
        "x=input(0)",
        "x=input(4294967295,2)",
        "x=input(3); x = 1",
        "input(5)",
        "x + 1",
        "[1,2]+[1,2,3]",
        "[[1],[2,3]]",
        "1 / 0",
        "x=input(2,3);x@x",
        "sqrt()",
        "transpose(1)",
        "1e200",
        "rowmean(0)",
        "arange(1,2)",
        "reshape([1,2],3)",
        "log(1",
        "3(2)",
        "arange(8) + ",
        "1..2",
        "0<1<2",
        "max(1,2,3)",
    ] {
        assert!(compile(src, &Shapes::new()).is_err(), "{src}");
    }
}

#[test]
fn lower_all_variants() -> Result<()> {
    for src in [
        "x=input(13,7); dx=shift(x,1,-1)-x; where(dx>0,clamp(dx,0,1),0)",
        "x=input(64); where(x<=0,-x,x)",
        "x=input(16,16);v=x@x;where(v>0,v,-v)",
        "x=input(3,137);softmax(x)",
        "x=input(3,513);softmax(x)",
        include_str!("../examples/linear.ff"),
        include_str!("../examples/map.ff"),
        include_str!("../examples/normalize.ff"),
        include_str!("../examples/dot.ff"),
        include_str!("../examples/attention.ff"),
        "x=input(23,21);w=input(21,27);relu(x@w+0.1)",
        "x=input(7,1,3); y=input(2,1); sigmoid(x+y)",
        "x=input(9,7);softmax(x*2)-1",
        "x=input(33554432); x*2",
        "2*3",
        "x=input(2,3);transpose(x)",
    ] {
        let g = compile(src, &Shapes::new())?;
        let p = plan(&g)?;
        for s in &p.stages {
            for c in s.candidates(&g) {
                let k = lower(&g, s, c)?;
                let outputs = translate(&k, &Target::ALL)
                    .unwrap_or_else(|e| panic!("{src} / {c:?}: {e:#}\n{}", k.wgsl));
                assert_eq!(outputs.len(), 5);
                for artifact in outputs {
                    assert!(!artifact.entry.is_empty());
                    if artifact.target == Target::Vulkan {
                        assert_eq!(&artifact.bytes[..4], &[3, 2, 35, 7]);
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn masks_stencils_and_input_shapes() -> Result<()> {
    assert_eq!(
        eval("shift([[1,2,3],[4,5,6]],1,-1)")?,
        [4., 4., 5., 4., 4., 5.]
    );
    assert_eq!(
        eval("x = [-2,-1,0,1,2]; where(x < 0, -x, clamp(x*3,0,4))")?,
        [2., 1., 0., 3., 4.]
    );
    assert_eq!(
        eval("x=arange(3); (x==1)+(x!=0)+(x>=2)+(1<=x)")?,
        [0., 3., 3.]
    );
    assert_eq!(
        eval("where([[1],[0]],[1,2,3],4)")?,
        [1., 2., 3., 4., 4., 4.]
    );
    let (shapes, data) = parse_data(r#"{"x":[[1,2],[3,4]],"b":[-1,1],"s":2}"#)?;
    let g = compile("# input inference\nrelu(\n  s*x + b\n)", &shapes)?;
    assert_eq!(g.output_shape().dims(), [2, 2]);
    assert_eq!(cpu(&g, &data)?, [1., 5., 5., 9.]);
    assert!(parse_data(r#"{"x":[[],[]]}"#).is_err());
    assert!(compile("x=input(4);x", &shapes).is_err());
    assert!(cpu(&g, &Data::new()).is_err());
    assert!(eval("sqrt(-1)").is_err());
    assert!(compare(&[f32::NAN], &[f32::NAN]).is_err());
    assert!(compare(&[1.], &[1.1]).is_err());
    Ok(())
}

#[test]
fn graph_optimization_and_memory_lifetimes() -> Result<()> {
    let g = compile(
        "dead=input(7); x=input(9); a=sin(x)*1; b=sin(x); relu(a+b*2)",
        &Shapes::new(),
    )?;
    assert_eq!(g.inputs().len(), 1);
    assert!(g.optimizations().common > 0);
    assert!(g.optimizations().folded > 0);
    assert!(g.optimizations().dead > 0);
    let p = plan(&g)?;
    assert_eq!(p.stages.len(), 1);
    assert_eq!(
        lower(&g, &p.stages[0], p.defaults()[0])?
            .wgsl
            .matches("sin(")
            .count(),
        1
    );
    for source in [
        include_str!("../examples/edges.ff"),
        include_str!("../examples/linear.ff"),
    ] {
        let graph = compile(source, &Shapes::new())?;
        assert_eq!(plan(&graph)?.stages.len(), 1);
    }
    let g = compile(include_str!("../examples/attention.ff"), &Shapes::new())?;
    let p = plan(&g)?;
    assert_eq!(p.stages.len(), 3);
    assert_eq!(p.slots[&p.stages[0].output], p.slots[&p.stages[2].output]);
    assert_eq!(p.slot_bytes.len(), 5);
    let g = compile("x=input(10000000);mean(x)", &Shapes::new())?;
    assert_eq!(g.optimizations().split_reductions, 2);
    assert_eq!(plan(&g)?.stages.len(), 3);
    Ok(())
}

#[test]
fn splits_large_maps_and_preserves_portable_limits() -> Result<()> {
    let mut src = String::new();
    let mut terms = vec![];
    for i in 0..17 {
        src.push_str(&format!("x{i}=input(11);"));
        terms.push(format!("x{i}"));
    }
    let g = compile(&(src + &terms.join("+")), &Shapes::new())?;
    let p = plan(&g)?;
    assert!(p.stages.len() > 1);
    for s in &p.stages {
        assert!(s.inputs.len() <= 7);
        for x in &s.inputs {
            assert_ne!(p.slots[x], p.slots[&s.output]);
        }
    }
    for src in [
        "x=input(33554432); x+1",
        "x=input(65537,3);softmax(x)",
        "x=input(33554432,1);w=input(1,1);x@w",
    ] {
        let g = compile(src, &Shapes::new())?;
        let p = plan(&g)?;
        for s in &p.stages {
            for c in s.candidates(&g) {
                let k = lower(&g, s, c)?;
                assert!(k.dispatch.iter().all(|&d| (1..=65535).contains(&d)));
                assert!(k.workgroup.iter().product::<u32>() <= 256);
                translate(&k, &Target::ALL)?;
            }
        }
    }
    Ok(())
}

#[test]
fn adversarial_front_end_limits() {
    for src in [
        "(".repeat(50000),
        "-".repeat(50000),
        "1+".repeat(300),
        "[".repeat(700),
        "x=arange(7); shift(x,1,1)".into(),
        "x=input(1,7);shift(x,-999999999,0)".into(),
    ] {
        assert!(compile(&src, &Shapes::new()).is_err());
    }
}
