//! Runtime commands. A compiler-only build omits these, including the GPU dependencies.
use super::*;

#[derive(Args)]
pub(crate) struct Direct {
    #[command(flatten)]
    args: ExecutionOptions,
    #[command(flatten)]
    source: SourceOptions,
    /// Image inputs in image, image2 order
    #[arg(short,long,conflicts_with_all=["data","demo"])]
    input: Vec<PathBuf>,
    /// Destination PNG (default render.png or scene.png)
    #[arg(short, long)]
    out: Option<PathBuf>,
    /// Write a visible depth PNG
    #[arg(long)]
    depth_out: Option<PathBuf>,
    /// Write little-endian f32 depth values
    #[arg(long)]
    depth_raw: Option<PathBuf>,
    /// Time 3 to 101 GPU executions after warmup, excluding transfers and file I/O
    #[arg(long, value_name = "SAMPLES")]
    bench: Option<usize>,
    /// Include the device, tuning report and timings as JSON
    #[arg(long)]
    json: bool,
}

impl Direct {
    pub fn execute(
        self,
        file: Option<PathBuf>,
        expr: Option<String>,
        lang: Language,
    ) -> Result<()> {
        let t = |key| lang.text(key);
        let args = self.args;
        ensure!(
            self.input.len() <= 2,
            "At most two image inputs are supported"
        );
        let (shapes, mut data) = tensor_data(args.data.as_deref())?;
        let decode = Instant::now();
        let images = self
            .input
            .iter()
            .map(|p| render::load_image(p).with_context(|| format!("Reading {}", p.display())))
            .collect::<Result<Vec<_>>>()?;
        let decode_ms = decode.elapsed().as_secs_f64() * 1e3;
        let start = Instant::now();
        let compiler = self
            .source
            .compiler(shapes, images.first().map(|i| [i.width(), i.height()]));
        let program = match &file {
            Some(path) => compiler.load(path)?,
            None => compiler.compile(expr.as_deref().context("Missing expression")?)?,
        };
        let load_ms = start.elapsed().as_secs_f64() * 1e3;
        let kind = program.kind();
        ensure!(
            kind == Kind::Scene || (self.depth_out.is_none() && self.depth_raw.is_none()),
            "Depth output requires a scene"
        );
        ensure!(
            kind == Kind::Compute || (!args.demo && args.data.is_none() && !args.full),
            "--data, --demo and --full require a compute program"
        );
        ensure!(
            kind == Kind::Render || images.is_empty(),
            "Only picture programs accept -i"
        );
        let mut result_path = None;
        let inputs = if let Program::Compute(g) = &program {
            ensure!(self.out.is_none(), "Tensor results are printed to stdout");
            if args.demo {
                data = demo_data(g);
            }
            g.validate_data(&data)
                .context("Supply inputs with --data or generate test values with --demo")?;
            Inputs::Tensors(data)
        } else {
            let name = if kind == Kind::Scene {
                "scene.png"
            } else {
                "render.png"
            };
            let out = self.out.unwrap_or_else(|| name.into());
            let mut paths = std::collections::HashSet::new();
            for path in std::iter::once(&out)
                .chain(&self.depth_out)
                .chain(&self.depth_raw)
            {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if self.depth_raw.as_ref() == Some(path) {
                    ensure!(
                        matches!(ext, "bin" | "f32"),
                        "Raw depth requires .bin or .f32"
                    );
                } else {
                    ensure!(
                        ext.eq_ignore_ascii_case("png"),
                        "Images require a .png extension"
                    );
                }
                let full = path.canonicalize().unwrap_or(std::path::absolute(path)?);
                ensure!(paths.insert(full.clone()), "Output paths must be distinct");
                for src in file.iter().chain(&self.input) {
                    ensure!(
                        src.canonicalize()? != full,
                        "Output must not overwrite an input"
                    );
                }
            }
            result_path = Some(out);
            if kind == Kind::Render {
                Inputs::Images(images)
            } else {
                Inputs::None
            }
        };
        if let Some(n) = self.bench {
            ensure!((3..=101).contains(&n), "Use 3 to 101 benchmark samples");
        }
        let options = Options {
            tune: args.tune.unwrap_or(if self.bench.is_some() {
                Tune::Refresh
            } else {
                Tune::Auto
            }),
            verify: args.verify,
            cache: (!args.no_cache).then_some(args.cache),
            samples: self.bench.unwrap_or(args.samples),
        };
        let start = Instant::now();
        let rt = Runtime::open(args.device)?;
        ensure!(
            !rt.is_cpu() || self.bench.is_none(),
            "Benchmarking requires a GPU"
        );
        let mut job = rt.prepare_with_options(&program, inputs, &options)?;
        let prepare_ms = start.elapsed().as_secs_f64() * 1e3;
        eprintln!("{}", rt.device());
        for r in job.reports() {
            eprintln!("  {}  {}  ({})", r.kind, r.selected, r.source);
            for trial in &r.trials {
                eprintln!("    {}  {:.3} µs", trial.name, trial.timing.median_us);
            }
            for reason in &r.rejected {
                eprintln!("    {} {reason}", t("Rejected"));
            }
        }
        let start = Instant::now();
        let output = job.run()?;
        let run_ms = start.elapsed().as_secs_f64() * 1e3;
        let benchmark = self.bench.map(|n| job.benchmark(n)).transpose()?;
        if let Some(timing) = &benchmark {
            eprintln!(
                "{} {:.3} µs · {} {} · {}",
                t("Median"),
                timing.median_us,
                timing.samples,
                t("samples"),
                rt.timer()
            );
        }
        if let Some(delta) = job.picture_verification() {
            eprintln!(
                "{} · {} {delta}/255",
                t("CPU check passed"),
                t("max channel error")
            );
        }
        if let Some(diff) = job.scene_verification() {
            eprintln!(
                "{} · {} {} · {} {} · {} {} · {} {:.4}/255",
                t("CPU check passed"),
                t("pixels"),
                diff.pixels,
                t("color mismatches"),
                diff.color_mismatches,
                t("depth mismatches"),
                diff.depth_mismatches,
                t("mean channel error"),
                diff.mean_channel_error
            );
        }
        let mut report = if self.json {
            let mut report = json!({"kind":kind,"device":rt.gpu().map_or(rt.device(),|gpu|gpu.name.as_str()),
                "backend":rt.backend(),"timer":rt.timer(),"reports":job.reports(),
                "prepare_ms":prepare_ms,"load_ms":load_ms,"decode_ms":decode_ms,"cpu_checked":args.verify});
            if let [r] = job.reports() {
                report["report"] = json!(r);
            }
            if rt.is_cpu() {
                report["cpu_ms"] = json!(run_ms);
            } else {
                report["run_readback_ms"] = json!(run_ms);
            }
            if let Some(b) = benchmark {
                report["benchmark"] = json!(b);
            }
            report
        } else {
            serde_json::Value::Null
        };
        if let Output::Tensor { shape, values } = &output {
            let n = if args.full {
                values.len()
            } else {
                values.len().min(16)
            };
            let mut result =
                json!({"shape":shape,"values":&values[..n],"truncated":n!=values.len()});
            if self.json {
                result
                    .as_object_mut()
                    .unwrap()
                    .append(report.as_object_mut().unwrap());
            }
            println!("{result}");
            return Ok(());
        }
        let path = result_path.context("Missing image path")?;
        let save = Instant::now();
        output.save_png(&path)?;
        if let Output::Scene(frame) = &output {
            if let Some(depth) = &self.depth_out {
                render::save_png(&frame.depth_image(), depth)?;
            }
            if let Some(raw) = &self.depth_raw {
                save_depth(raw, &frame.depth)?;
            }
        }
        let (width, height) = output.color()?.dimensions();
        let samples = match &program {
            Program::Scene(s) => {
                if self.json {
                    report["stats"] = json!(s.info());
                    report["time"] = json!(self.source.time.unwrap_or(0.));
                    report["depth_file"] = json!(self.depth_out);
                    report["depth_raw"] = json!(self.depth_raw);
                    report["verification"] = json!(job.scene_verification());
                }
                s.samples_per_pixel()
            }
            Program::Render(p) => {
                if self.json {
                    report["inputs"] = json!(self.input);
                    report["optimizations"] = json!(p.optimizations());
                    report["verified_max_channel_error"] = json!(job.picture_verification());
                }
                p.samples_per_pixel()
            }
            Program::Compute(_) => unreachable!(),
        };
        if self.json {
            report["file"] = json!(path);
            report["width"] = json!(width);
            report["height"] = json!(height);
            report["samples_per_pixel"] = json!(samples);
            report["format"] = json!("rgba8unorm");
            report["save_png_ms"] = json!(save.elapsed().as_secs_f64() * 1e3);
            println!("{}", serde_json::to_string_pretty(&report)?);
        } else {
            println!(
                "{} {}  {width}×{height} RGBA8 · {samples} {}",
                t("Wrote"),
                path.display(),
                t("spp")
            );
        }
        Ok(())
    }
}

/// Legacy syntax only. Parsing, preparation, execution and reporting all use Direct.
#[derive(Args)]
pub(crate) struct Graphics {
    #[arg(conflicts_with = "expr")]
    file: Option<PathBuf>,
    #[arg(short, long, allow_hyphen_values = true)]
    expr: Option<String>,
    #[command(flatten)]
    run: Direct,
}
impl Graphics {
    pub fn execute(mut self, kind: Kind, lang: Language) -> Result<()> {
        let source = &mut self.run.source;
        ensure!(
            source.kind.is_none_or(|k| k == kind) && !source.render && !source.scene,
            "Conflicting program kind"
        );
        source.kind = Some(kind);
        if self.file.is_none() && self.expr.is_none() {
            ensure!(
                kind == Kind::Render && !self.run.input.is_empty(),
                "Provide a file or --expr"
            );
            self.expr = Some("image".into());
        }
        self.run.execute(self.file, self.expr, lang)
    }
}

pub fn save_depth(path: &Path, values: &[f32]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(target_endian = "little")]
    fs::write(path, bytemuck::cast_slice(values))?;
    #[cfg(target_endian = "big")]
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(fs::File::create(path)?);
        for z in values {
            file.write_all(&z.to_le_bytes())?;
        }
        file.flush()?;
    }
    Ok(())
}
