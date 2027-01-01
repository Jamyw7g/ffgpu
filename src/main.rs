mod cli;
#[cfg(feature = "native")]
mod view;
#[cfg(feature = "native")]
use cli::{Direct, Graphics};
use cli::{ExportOptions, SourceOptions, locale::Language};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use ffgpu::*;
use serde_json::json;
#[cfg(feature = "native")]
use std::time::Instant;
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(version)]
#[cfg_attr(
    not(feature = "native"),
    command(
        about = "Compile and validate portable GPU programs without a GPU runtime",
        after_help = "Try ffgpu compile examples/ball.ff -t metal,opengl -o shaders"
    )
)]
#[cfg_attr(
    feature = "native",
    command(
        about = "Run a portable GPU program or compile it for a native host",
        after_help = "Try ffgpu run examples/ball.ff -o ball.png or ffgpu compile examples/ball.ff -t metal -o shaders"
    )
)]
struct Cli {
    /// Language for help and summaries
    #[arg(long, global = true, value_enum, default_value = "en")]
    lang: Language,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    #[cfg(feature = "native")]
    /// Run a tensor, picture, scene or model on the selected device
    Run {
        file: PathBuf,
        #[command(flatten)]
        run: Direct,
    },
    /// Compile the same source offline into native shaders, resources and binding metadata
    #[command(visible_alias = "build")]
    Compile {
        file: PathBuf,
        #[command(flatten)]
        source: SourceOptions,
        /// Output package directory
        #[arg(short, long, default_value = "out")]
        out: PathBuf,
        #[command(flatten)]
        export: ExportOptions,
        /// Include alternative implementations for on-device tuning
        #[arg(long)]
        variants: bool,
        /// Optional JSON inputs or @file for inferring tensor shapes
        #[arg(long)]
        data: Option<String>,
    },
    #[cfg(feature = "native")]
    /// Evaluate an inline program with the same runtime as run
    Eval {
        source: String,
        #[command(flatten)]
        run: Direct,
    },
    /// Validate the program and inspect shapes, fusion, candidates and memory usage
    Check {
        file: PathBuf,
        #[command(flatten)]
        source: SourceOptions,
        /// Optional JSON inputs or @file for inferring tensor shapes
        #[arg(long)]
        data: Option<String>,
        /// Print the validation report as JSON
        #[arg(long)]
        json: bool,
    },
    #[cfg(feature = "native")]
    /// Render a PNG using optional PNG, JPEG or WebP inputs
    #[command(hide = true)]
    Render(Graphics),
    #[cfg(feature = "native")]
    /// Render a 3D scene with meshes, materials, lighting and depth
    #[command(hide = true)]
    Scene(Graphics),
    #[cfg(feature = "native")]
    /// Package scenes, OBJ, GLB or glTF models into an interactive WebGPU page
    View {
        #[arg(required=true, num_args=1..)]
        files: Vec<PathBuf>,
        /// Standalone HTML file with models, textures, shaders and CPU reference images
        #[arg(short, long, default_value = "out/scene.html")]
        out: PathBuf,
        /// Preview resolution (default 1920x1152)
        #[arg(long, value_parser=parse_size)]
        size: Option<[u32; 2]>,
        /// Samples per pixel for both the WebGPU scene and the offline preview
        #[arg(long, value_enum, default_value = "auto")]
        aa: Antialias,
        /// Initial animation time in seconds
        #[arg(long, default_value_t = 0., allow_hyphen_values = true)]
        time: f32,
    },
    #[cfg(feature = "native")]
    /// Retune and compare against the CPU using seeded test inputs by default
    Bench {
        file: PathBuf,
        #[command(flatten)]
        run: ExecutionOptions,
        /// Export the selected schedule to a directory
        #[arg(short, long)]
        out: Option<PathBuf>,
        #[command(flatten)]
        export: ExportOptions,
        /// Skip CPU verification but still compare candidates
        #[arg(long, conflicts_with = "verify")]
        skip_cpu: bool,
        /// Print the complete timing report as JSON
        #[arg(long)]
        json: bool,
    },
    #[cfg(feature = "native")]
    /// Show the selected GPU and timer
    Info {
        /// Select the GPU backend
        #[arg(long, value_enum, default_value = "auto")]
        backend: Backend,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Antialias {
    Auto,
    #[value(name = "1")]
    Single,
    #[value(name = "4")]
    Four,
    #[value(name = "16")]
    Sixteen,
}
impl Antialias {
    fn samples(self, [width, height]: [u32; 2]) -> u32 {
        match self {
            Self::Auto => default_scene_samples([width, height]),
            Self::Single => 1,
            Self::Four => 4,
            Self::Sixteen => 16,
        }
    }
}

#[cfg(feature = "native")]
#[derive(Args)]
struct ExecutionOptions {
    /// JSON object or @filename, e.g. '{"x":[1,2,3]}'
    #[arg(long)]
    data: Option<String>,
    /// Use reproducible input values in [-1, 1)
    #[arg(long, conflicts_with = "data")]
    demo: bool,
    /// auto falls back to the CPU when no GPU is available
    #[arg(long, value_enum, default_value = "auto")]
    device: Device,
    /// auto checks the cache and tunes large jobs on first use. bench defaults to refresh
    #[arg(long, value_enum)]
    tune: Option<Tune>,
    /// Verify each stage against the CPU
    #[arg(long)]
    verify: bool,
    /// Print all results (default limit 16 values)
    #[arg(long)]
    full: bool,
    /// Number of timed samples
    #[arg(long, default_value_t = 7)]
    samples: usize,
    /// Tuning cache directory
    #[arg(long, default_value = ".ffgpu")]
    cache: PathBuf,
    /// Disable tuning cache reads and writes
    #[arg(long)]
    no_cache: bool,
}

fn load(file: PathBuf) -> Result<String> {
    fs::read_to_string(&file).with_context(|| format!("Could not read {}", file.display()))
}

fn tensor_data(data: Option<&str>) -> Result<(Shapes, Data)> {
    match data {
        Some(d) => {
            if let Some(path) = d.strip_prefix('@') {
                parse_data(&load(path.into())?)
            } else {
                parse_data(d)
            }
        }
        None => Ok(Default::default()),
    }
}

fn check(plan: &Plan<'_>, as_json: bool, lang: Language) -> Result<()> {
    let t = |key| lang.text(key);
    let g = plan.graph;
    let mut stages = vec![];
    for (i, s) in plan.stages.iter().enumerate() {
        let choices = s.candidates(g);
        for c in &choices {
            translate(&lower(g, s, *c)?, &Target::ALL)
                .with_context(|| format!("Stage {i}, {}", c.label()))?;
        }
        stages.push(
            json!({"stage":s,"candidates":choices.iter().map(|c|c.label()).collect::<Vec<_>>()}),
        );
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "kind":"compute","targets":Target::ALL,"inputs":g.inputs(),"output":g.output_shape(),"stages":stages,"optimizations":g.optimizations(),
                "slot_bytes":plan.slot_bytes,"slots":plan.slots,
            }))?
        );
    } else {
        for (name, shape) in g.inputs() {
            println!("{name}  f32{:?}", shape.dims());
        }
        let stats = g.optimizations();
        println!(
            "{} f32{:?} · {} {} · {} {} · {} {}",
            t("Output"),
            g.output_shape().dims(),
            t("dispatches"),
            plan.stages.len(),
            t("buffers"),
            plan.slot_bytes.len(),
            t("bytes"),
            plan.slot_bytes.iter().sum::<u64>()
        );
        println!(
            "{} {} · {} {} · {} {} · {} {}",
            t("Constant and identity folds"),
            stats.folded,
            t("common expressions"),
            stats.common,
            t("removed nodes"),
            stats.dead,
            t("split reductions"),
            stats.split_reductions
        );
        for (i, s) in plan.stages.iter().enumerate() {
            let choices = s.candidates(g);
            println!(
                "  {i}  {}  {:?} → {}  {} {}  {} {}",
                s.kind,
                s.inputs,
                s.output,
                t("default"),
                choices[0].label(),
                t("candidates"),
                choices.len()
            );
        }
        println!(
            "{}",
            t("All candidates passed WGSL validation and code generation for all five targets")
        );
    }
    Ok(())
}

#[cfg(feature = "native")]
fn benchmark(
    source: &str,
    args: ExecutionOptions,
    out: Option<PathBuf>,
    export: ExportOptions,
    skip_cpu: bool,
    as_json: bool,
    lang: Language,
) -> Result<()> {
    let t = |key| lang.text(key);
    let targets = export.for_benchmark(out.as_deref())?;
    let (shapes, mut data) = tensor_data(args.data.as_deref())?;
    let g = compile(source, &shapes)?;
    ensure!(
        shapes.keys().all(|k| g.inputs().contains_key(k)),
        "Unknown or unused input"
    );
    if args.demo || args.data.is_none() {
        data = demo_data(&g);
    }
    g.validate_data(&data)
        .context("Supply inputs with --data or generate test values with --demo")?;
    let gpu = args.device.open(false)?.context("bench requires a GPU")?;
    let p = plan(&g)?;
    let opt = Options {
        tune: args.tune.unwrap_or(Tune::Refresh),
        cache: (!args.no_cache).then_some(args.cache),
        verify: args.verify || !skip_cpu,
        samples: args.samples,
    };
    let start = Instant::now();
    let mut session = gpu.prepare(&p, &data, &opt)?;
    let prepare_ms = start.elapsed().as_secs_f64() * 1e3;
    let start = Instant::now();
    session.run()?;
    let run_ms = start.elapsed().as_secs_f64() * 1e3;
    if let Some(dir) = out {
        export
            .config(&targets, false)
            .write_plan(&p, &session.schedules(), dir)?;
    }
    if !as_json {
        eprintln!(
            "{} · {} · {}{}",
            gpu.name,
            gpu.backend,
            gpu.timer(),
            if opt.verify {
                format!(" · {}", t("CPU verified"))
            } else {
                String::new()
            }
        );
        for (i, r) in session.reports().iter().enumerate() {
            eprintln!("  {i}  {}  {}  ({})", r.kind, r.selected, r.source);
            for t in &r.trials {
                eprintln!(
                    "     {:<18} {:>10.3} µs  {} {:.3e}",
                    t.name,
                    t.timing.median_us,
                    lang.text("max absolute error"),
                    t.max_abs_error
                );
            }
            for rejected in &r.rejected {
                eprintln!("     {} {rejected}", t("Rejected"));
            }
        }
    }
    let stats = session.benchmark(args.samples)?;
    if !as_json {
        for trial in &session.comparison().trials {
            eprintln!(
                "  {}  {:<22} {:.3} µs",
                t("Full graph"),
                trial.profiles.join("/"),
                trial.timing.median_us
            );
        }
        for rejected in &session.comparison().rejected {
            eprintln!("  {} {rejected}", t("Rejected"));
        }
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"device":gpu.name,"backend":gpu.backend,
                "timer":gpu.timer(),"cpu_checked":opt.verify,"prepare_ms":prepare_ms,"run_readback_ms":run_ms,
                "inputs":g.inputs(),"output":g.output_shape(),"slot_bytes":p.slot_bytes,
                "stages":session.reports(),"comparison":session.comparison(),"graph":stats}))?
        );
    } else {
        println!(
            "{} {:.3} µs  {} {:.3}–{:.3} µs  {} {} × {} {}",
            t("Full graph median"),
            stats.median_us,
            t("range"),
            stats.min_us,
            stats.max_us,
            stats.samples,
            t("samples"),
            stats.batch,
            t("iterations")
        );
        println!(
            "{} {:.3} ms  {} {:.3} ms",
            t("Preparation"),
            prepare_ms,
            t("execution with readback"),
            run_ms
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let Cli { lang, command } = cli::locale::parse();
    let t = |key| lang.text(key);
    match command {
        #[cfg(feature = "native")]
        Command::Render(args) => args.execute(Kind::Render, lang),
        #[cfg(feature = "native")]
        Command::Scene(args) => args.execute(Kind::Scene, lang),
        #[cfg(feature = "native")]
        Command::View {
            files,
            out,
            size,
            aa,
            time,
        } => {
            let size = size.unwrap_or([1920, 1152]);
            view::write(&files, &out, size, time, aa.samples(size), lang)
        }
        #[cfg(feature = "native")]
        Command::Eval { source, run } => run.execute(None, Some(source), lang),
        #[cfg(feature = "native")]
        Command::Run { file, run } => run.execute(Some(file), None, lang),
        #[cfg(feature = "native")]
        Command::Bench {
            file,
            run: args,
            out,
            export,
            skip_cpu,
            json,
        } => benchmark(&load(file)?, args, out, export, skip_cpu, json, lang),
        Command::Check {
            file,
            source,
            data,
            json,
        } => {
            let program = source.load(&file, data.as_deref())?;
            match program {
                Program::Scene(s) => {
                    let [w, h] = s.size();
                    let samples = s.samples_per_pixel();
                    s.check()?;
                    let info = s.info();
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(
                                &json!({"kind":"scene","targets":Target::ALL,"stats":info})
                            )?
                        );
                    } else {
                        println!(
                            "{w}×{h} · {samples} {} · {} {} · {} {} · {} {} · {} {} · {} {}",
                            t("samples/pixel"),
                            t("draws"),
                            info.draws,
                            t("triangles"),
                            info.triangles,
                            t("textures"),
                            info.textures,
                            t("lights"),
                            info.lights,
                            t("depth test"),
                            t(if info.depth { "enabled" } else { "disabled" })
                        );
                        println!(
                            "{} · {} {}",
                            t("Compiled vertex/fragment pairs for all five targets"),
                            t("pairs"),
                            info.shader_pairs
                        );
                    }
                    Ok(())
                }
                Program::Render(pic) => {
                    let [w, h] = pic.size();
                    let samples = pic.samples_per_pixel();
                    pic.check()?;
                    let stats = pic.optimizations();
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "kind":"render","samples_per_pixel":samples,"width":w,"height":h,"inputs":pic.inputs(),"format":"rgba8unorm",
                                "draws":1,"targets":Target::ALL,"optimizations":stats
                            }))?
                        );
                    } else {
                        let names = pic.inputs();
                        println!(
                            "{} {w}×{h} RGBA8 · {samples} {} · {} · {} {}  {}",
                            t("Output"),
                            t("samples/pixel"),
                            t("1 draw per frame"),
                            t("inputs"),
                            names.len(),
                            names.join(", ")
                        );
                        println!(
                            "{} {} · {} {} · {} {}",
                            t("Constant and identity folds"),
                            stats.folded,
                            t("common expressions"),
                            stats.common,
                            t("removed nodes"),
                            stats.dead
                        );
                        println!(
                            "{}",
                            t(
                                "Vertex and fragment shaders passed WGSL validation and code generation for all five targets"
                            )
                        );
                    }
                    Ok(())
                }
                Program::Compute(g) => check(&plan(&g)?, json, lang),
            }
        }
        Command::Compile {
            file,
            source,
            out,
            export,
            variants,
            data,
        } => {
            let targets = export.targets()?;
            let program = source.load(&file, data.as_deref())?;
            let manifest = export.config(&targets, variants).write(&program, &out)?;
            println!(
                "{} {} · {} {} · {}",
                t("Compiled"),
                manifest["kind"].as_str().unwrap(),
                t("targets"),
                targets.len(),
                out.join("manifest.json").display()
            );
            Ok(())
        }
        #[cfg(feature = "native")]
        Command::Info { backend } => {
            #[cfg(target_os = "macos")]
            if matches!(backend, Backend::Opengl) {
                let runtime = Runtime::open(Device::Opengl)?;
                println!(
                    "{} · {} · {}",
                    runtime.device(),
                    runtime.timer(),
                    t("graphics only")
                );
                println!(
                    "{} {} {}",
                    t("Render target limit"),
                    runtime.max_render_dimension(),
                    t("per axis")
                );
                return Ok(());
            }
            let gpu = Gpu::open(backend)?;
            println!("{} · {} · {}", gpu.name, gpu.backend, gpu.timer());
            let limits = gpu.device().limits();
            println!(
                "{} {} {} · {} {} MiB",
                t("2D texture limit"),
                limits.max_texture_dimension_2d,
                t("per axis"),
                t("readback buffer limit"),
                limits.max_buffer_size >> 20
            );
            Ok(())
        }
    }
}

fn parse_size(text: &str) -> Result<[u32; 2], String> {
    let bad = || {
        format!(
            "Expected WIDTHxHEIGHT with integer dimensions from 1 to {}, e.g. 1280x720",
            render::MAX_DIMENSION
        )
    };
    let (w, h) = text.split_once(['x', 'X', '×']).ok_or_else(bad)?;
    let dimension = |s: &str| {
        s.parse::<u32>()
            .ok()
            .filter(|v| (1..=render::MAX_DIMENSION).contains(v))
            .ok_or_else(bad)
    };
    Ok([dimension(w)?, dimension(h)?])
}

#[cfg(test)]
#[test]
fn command_structure_is_consistent() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
}
