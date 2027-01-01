//! Device-independent front end shared by direct execution and offline export.
use crate::{
    Export, Graph, Package, Shapes, Target, compile, package::Destination, parser, plan,
    render::Picture, scene::Scene,
};
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::Path, sync::Arc};

/// Named in-memory assets for compilers embedded in browsers, build tools and engines.
pub type AssetMap = std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>;

pub const DEFAULT_SIZE: [u32; 2] = [1280, 720];

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Compute,
    Render,
    Scene,
}

/// Compile without opening an adapter. Explicit kinds also disambiguate a
/// scalar expression such as "0.5" (a number or a full grayscale image).
#[derive(Default, Clone, Debug)]
pub struct Compiler {
    pub kind: Option<Kind>,
    pub size: Option<[u32; 2]>,
    pub samples_per_pixel: Option<u32>,
    pub time: Option<f32>,
    pub shapes: Shapes,
}

/// Immutable, cheap to clone and reusable with any number of devices and targets.
#[derive(Debug, Clone)]
pub enum Program {
    Compute(Arc<Graph>),
    Render(Arc<Picture>),
    Scene(Arc<Scene>),
}

pub fn default_scene_samples([width, height]: [u32; 2]) -> u32 {
    if width.max(height) <= 4096 && width * height <= 8_388_608 {
        4
    } else {
        1
    }
}

impl Compiler {
    pub fn load(&self, file: impl AsRef<Path>) -> Result<Program> {
        let file = file.as_ref();
        let source = self.read_source(file)?;
        self.compile_at(&source, file.parent().unwrap_or(Path::new(".")))
            .with_context(|| format!("Compiling {}", file.display()))
    }

    pub(crate) fn read_source(&self, file: &Path) -> Result<String> {
        let model = file
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                ["obj", "gltf", "glb"]
                    .iter()
                    .any(|m| ext.eq_ignore_ascii_case(m))
            });
        if model {
            ensure!(
                self.kind.is_none_or(|k| k == Kind::Scene),
                "Models require a scene"
            );
            let name = file
                .file_name()
                .and_then(|s| s.to_str())
                .context("Expected a UTF-8 model filename")?;
            return Ok(format!("draw({})", serde_json::to_string(name)?));
        }
        fs::read_to_string(file).with_context(|| format!("Could not read {}", file.display()))
    }

    // A flat buffer does not override an explicit tensor declaration or shape.
    // It supplies a one-dimensional shape only for otherwise free inputs.
    #[cfg(any(feature = "native", target_arch = "wasm32"))]
    pub(crate) fn infer_vectors<'a>(
        &mut self,
        source: &str,
        lengths: impl Iterator<Item = (&'a str, usize)>,
    ) -> Result<()> {
        let mut lengths = lengths.peekable();
        if lengths.peek().is_none() {
            return Ok(());
        }
        ensure!(source.len() <= 4 * 1024 * 1024, "Source exceeds 4 MiB");
        let tokens = parser::lex(source, true)?;
        let declared: std::collections::HashSet<_> = tokens
            .windows(4)
            .filter(|p| p[1].text == "=" && p[2].text == "input" && p[3].text == "(")
            .map(|p| p[0].text)
            .collect();
        for (name, count) in lengths {
            if !declared.contains(name) && !self.shapes.contains_key(name) {
                self.shapes
                    .insert(name.to_owned(), crate::Shape::new([u32::try_from(count)?])?);
            }
        }
        Ok(())
    }

    pub fn compile(&self, source: &str) -> Result<Program> {
        self.compile_at(source, Path::new("."))
    }

    pub fn compile_at(&self, source: &str, assets: &Path) -> Result<Program> {
        self.compile_from(source, assets, None)
    }
    /// Resolve all model files, materials and textures from the supplied map.
    /// A missing asset is an error even when it exists on the host filesystem.
    pub fn compile_with_assets(&self, source: &str, files: &AssetMap) -> Result<Program> {
        self.compile_from(source, Path::new(""), Some(files))
    }
    fn compile_from(
        &self,
        source: &str,
        assets: &Path,
        files: Option<&AssetMap>,
    ) -> Result<Program> {
        ensure!(source.len() <= 4 * 1024 * 1024, "Source exceeds 4 MiB");
        let kind = match self.kind {
            Some(kind) => kind,
            None => self.infer(source)?,
        };
        let [w, h] = self.size.unwrap_or(DEFAULT_SIZE);
        ensure!(
            kind == Kind::Compute || self.shapes.is_empty(),
            "Tensor inputs require a compute program"
        );
        ensure!(
            kind == Kind::Scene || self.time.is_none(),
            "Only scenes accept time"
        );
        match kind {
            Kind::Compute => {
                ensure!(
                    self.size.is_none() && self.samples_per_pixel.is_none(),
                    "Size and antialiasing require a picture or scene"
                );
                let graph = compile(source, &self.shapes)?;
                let inputs = graph.inputs();
                for name in self.shapes.keys() {
                    ensure!(
                        inputs.contains_key(name),
                        "Unknown or unused input {name}. Check the spelling or remove the extra input"
                    );
                }
                Ok(Program::Compute(Arc::new(graph)))
            }
            Kind::Render => {
                let mut picture = Picture::compile(source, w, h)?;
                picture.set_aa(self.samples_per_pixel.unwrap_or(1))?;
                Ok(Program::Render(Arc::new(picture)))
            }
            Kind::Scene => {
                let mut scene = Scene::compile_from(source, assets, files, w, h)?;
                scene.set_aa(
                    self.samples_per_pixel
                        .unwrap_or_else(|| default_scene_samples([w, h])),
                )?;
                scene.set_time(self.time.unwrap_or(0.))?;
                Ok(Program::Scene(Arc::new(scene)))
            }
        }
    }

    // Use tokens, never file names, substrings in comments or string contents.
    // A declared tensor called "image" or "v" must stay a tensor.
    fn infer(&self, source: &str) -> Result<Kind> {
        let tokens = parser::lex(source, true)?;
        let calls = |name: &str| {
            tokens
                .windows(2)
                .any(|pair| pair[0].text == name && pair[1].text == "(")
        };
        if calls("draw") {
            return Ok(Kind::Scene);
        }
        if !self.shapes.is_empty()
            || calls("input")
            || tokens.iter().any(|t| matches!(t.text, "@" | "["))
        {
            return Ok(Kind::Compute);
        }
        let pixel_var = ["image", "image2", "width", "height", "x", "y", "u", "v"]
            .into_iter()
            .any(|name| {
                tokens.iter().any(|t| t.text == name)
                    && !tokens
                        .windows(2)
                        .any(|pair| pair[0].text == name && pair[1].text == "=")
            });
        let pixel_call = tokens.windows(2).any(|p| {
            p[1].text == "("
                && matches!(
                    p[0].text,
                    "rgb"
                        | "rgba"
                        | "rgb8"
                        | "rgba8"
                        | "red"
                        | "green"
                        | "blue"
                        | "alpha"
                        | "luma"
                        | "gray"
                        | "invert"
                        | "opacity"
                        | "over"
                        | "circle"
                        | "sample"
                        | "noise"
                        | "shift"
                        | "blur"
                        | "edges"
                        | "sharpen"
                        | "rect"
                        | "mix"
                        | "smoothstep"
                        | "length"
                        | "fract"
                )
        });
        if pixel_var || pixel_call || self.size.is_some() || self.samples_per_pixel.is_some() {
            Ok(Kind::Render)
        } else {
            Ok(Kind::Compute)
        }
    }
}

impl Program {
    pub fn load(file: impl AsRef<Path>) -> Result<Self> {
        Compiler::default().load(file)
    }
    pub fn compile(source: &str) -> Result<Self> {
        Compiler::default().compile(source)
    }
    pub fn kind(&self) -> Kind {
        match self {
            Self::Compute(_) => Kind::Compute,
            Self::Render(_) => Kind::Render,
            Self::Scene(_) => Kind::Scene,
        }
    }
    pub fn export(&self, dir: impl AsRef<Path>, targets: &[Target]) -> Result<Value> {
        self.export_with_options(dir, targets, false, None)
    }
    pub fn export_with_options(
        &self,
        dir: impl AsRef<Path>,
        targets: &[Target],
        variants: bool,
        dxc: Option<&Path>,
    ) -> Result<Value> {
        Export {
            variants,
            dxc,
            ..Export::new(targets)
        }
        .write(self, dir)
    }

    /// Generate a native package without a GPU or any temporary files.
    pub fn emit(&self, targets: &[Target]) -> Result<Package> {
        self.emit_with_variants(targets, false)
    }
    pub fn emit_with_variants(&self, targets: &[Target], variants: bool) -> Result<Package> {
        Export {
            variants,
            ..Export::new(targets)
        }
        .emit(self)
    }

    pub(crate) fn generate(&self, dir: &mut Destination<'_>, config: &Export<'_>) -> Result<Value> {
        match self {
            Self::Compute(graph) => {
                let plan = plan(graph)?;
                plan.generate(dir, &plan.defaults(), config)
            }
            Self::Render(picture) => picture.generate(dir, config),
            Self::Scene(scene) => scene.generate(dir, config),
        }
    }
}

pub fn targets(text: &str) -> Result<Vec<Target>> {
    let mut targets = vec![];
    for name in text.split(',').map(str::trim) {
        if name == "all" {
            ensure!(
                text.trim() == "all",
                "Use all by itself or list explicit targets"
            );
            return Ok(Target::ALL.to_vec());
        }
        let Ok(t) = Target::from_str(name, true) else {
            bail!("Unknown target {name}. Choose opengl,vulkan,d3d,metal,webgpu")
        };
        if !targets.contains(&t) {
            targets.push(t);
        }
    }
    Ok(targets)
}
