//! The compiler can stream files to a build directory or return their bytes
//! directly to a host. Both paths use exactly the same code generation.
use crate::{Kind, Plan, Program, Schedule, Target};
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

/// A self-contained program. File names and entry points are in `manifest`.
/// The files also include the serialized `manifest.json` for easy deployment.
#[derive(Debug)]
pub struct Package {
    pub manifest: Value,
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Configuration shared by the compiler, the native ABI and measured schedules.
/// C++ bindings are optional. The WebGPU module is always emitted for WebGPU.
#[derive(Clone, Copy, Debug)]
pub struct Export<'a> {
    pub targets: &'a [Target],
    pub variants: bool,
    pub dxc: Option<&'a Path>,
    pub cpp: Option<&'a str>,
}
impl<'a> Export<'a> {
    pub fn new(targets: &'a [Target]) -> Self {
        Self {
            targets,
            variants: false,
            dxc: None,
            cpp: None,
        }
    }
    pub fn with_cpp(mut self, name: &'a str) -> Self {
        self.cpp = Some(name);
        self
    }
    /// Check options before loading assets, running a benchmark or writing any files.
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.targets.is_empty(), "Select at least one target");
        for (i, t) in self.targets.iter().enumerate() {
            ensure!(!self.targets[..i].contains(t), "Duplicate target {t:?}");
        }
        ensure!(
            self.dxc.is_none() || self.targets.contains(&Target::D3D),
            "--dxc requires a d3d target"
        );
        if let Some(name) = self.cpp {
            crate::cpp::validate(name, self.targets)?;
        }
        Ok(())
    }
    pub fn write(&self, program: &Program, dir: impl AsRef<Path>) -> Result<Value> {
        self.validate()?;
        program.generate(&mut Destination::Directory(dir.as_ref()), self)
    }
    pub fn emit(&self, program: &Program) -> Result<Package> {
        self.validate()?;
        ensure!(self.dxc.is_none(), "DXC requires a filesystem export");
        let mut files = BTreeMap::new();
        let manifest = program.generate(&mut Destination::Memory(&mut files), self)?;
        Ok(Package { manifest, files })
    }
    pub fn write_plan(
        &self,
        plan: &Plan<'_>,
        schedules: &[Schedule],
        dir: impl AsRef<Path>,
    ) -> Result<Value> {
        self.validate()?;
        plan.generate(&mut Destination::Directory(dir.as_ref()), schedules, self)
    }
}

pub(crate) enum Destination<'a> {
    Directory(&'a Path),
    Memory(&'a mut BTreeMap<String, Vec<u8>>),
}

impl Destination<'_> {
    pub fn create(&self) -> Result<()> {
        if let Self::Directory(path) = self {
            fs::create_dir_all(path)?;
        }
        Ok(())
    }
    pub fn read(&self, name: &str) -> Result<std::borrow::Cow<'_, [u8]>> {
        match self {
            Self::Directory(dir) => Ok(fs::read(dir.join(name))?.into()),
            Self::Memory(files) => Ok(files
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("Missing shader {name}"))?
                .as_slice()
                .into()),
        }
    }
    pub fn write(&mut self, name: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
        match self {
            Self::Directory(dir) => fs::write(dir.join(name), bytes)?,
            Self::Memory(files) => {
                files.insert(name.to_owned(), bytes.as_ref().to_vec());
            }
        }
        Ok(())
    }
    // All front ends, including a measured Plan, use the same deployable layout.
    pub fn finish(
        &mut self,
        mut manifest: Value,
        kind: Kind,
        config: &Export<'_>,
    ) -> Result<Value> {
        let targets = config.targets;
        manifest["version"] = Value::from(1);
        manifest["kind"] = serde_json::to_value(kind)?;
        manifest["targets"] = serde_json::to_value(targets)?;
        if config.dxc.is_some() {
            self.write("program.dx12", crate::dx12::commands(&manifest)?)?;
        }
        // The generated ES module has no dependencies on the FFGPU install.
        // Native hosts may consume just the shaders and manifest.
        if targets.contains(&Target::WebGPU) {
            let (runtime, entry, reader) = match kind {
                Kind::Compute => (include_str!("../runtime/webgpu.mjs"), "loadFFGPU", "text"),
                Kind::Render => (include_str!("../runtime/render.mjs"), "loadPicture", "text"),
                Kind::Scene => (
                    include_str!("../runtime/scene.mjs"),
                    "loadScene",
                    "readBytes",
                ),
            };
            let module = format!(
                r#"{runtime}
// The default reader uses fetch. Node and virtual filesystems can supply readBytes(URL).
export async function load(device, readBytes, options) {{
  const url = new URL("./manifest.json", import.meta.url);
  const text = readBytes && (async u => new TextDecoder().decode(await readBytes(u)));
  return {entry}(device, url, {reader}, options);
}}
"#
            );
            self.write("program.mjs", module)?;
        }
        if let Some(name) = config.cpp {
            let headers = crate::cpp::generate(self, &manifest, targets, name)?;
            manifest["cpp"] =
                serde_json::json!({"namespace":format!("ff_{name}"), "headers":headers});
        }
        // Publish the new manifest only when all referenced files are available.
        self.write("manifest.json", serde_json::to_vec_pretty(&manifest)?)?;
        Ok(manifest)
    }
    pub fn directory(&self) -> Result<&Path> {
        match self {
            Self::Directory(dir) => Ok(dir),
            Self::Memory(_) => bail!("DXC requires a filesystem export"),
        }
    }
}
