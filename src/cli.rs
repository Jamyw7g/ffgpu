//! The two common workflows share source parsing, sizing and input validation.
pub(crate) mod locale;
use super::*;
use std::path::Path;

#[derive(Args)]
pub(crate) struct SourceOptions {
    /// Override automatic program detection for an ambiguous expression
    #[arg(long, value_enum, conflicts_with_all=["render","scene"])]
    kind: Option<Kind>,
    /// Treat the source as a pixel program (alias for --kind render)
    #[arg(long, hide=true, conflicts_with_all=["scene","data"])]
    render: bool,
    /// Treat the source as a scene (alias for --kind scene)
    #[arg(long, hide = true, conflicts_with = "data")]
    scene: bool,
    /// Output dimensions, up to 16384 per axis
    #[arg(long,value_parser=parse_size)]
    size: Option<[u32; 2]>,
    /// Samples per pixel. Scenes default to auto, pictures to 1
    #[arg(long, value_enum)]
    aa: Option<Antialias>,
    /// Scene animation time in seconds
    #[arg(long, allow_hyphen_values = true)]
    time: Option<f32>,
}
impl SourceOptions {
    fn compiler(&self, shapes: Shapes, image_size: Option<[u32; 2]>) -> Compiler {
        let kind = if self.scene {
            Some(Kind::Scene)
        } else if self.render {
            Some(Kind::Render)
        } else {
            self.kind
        };
        let size = self.size.or(image_size);
        Compiler {
            kind,
            size,
            shapes,
            time: self.time,
            samples_per_pixel: self.aa.map(|aa| aa.samples(size.unwrap_or(DEFAULT_SIZE))),
        }
    }
    pub fn load(&self, file: &Path, data: Option<&str>) -> Result<Program> {
        let (shapes, _) = tensor_data(data)?;
        let program = self.compiler(shapes, None).load(file)?;
        ensure!(
            data.is_none() || program.kind() == Kind::Compute,
            "--data requires a compute program"
        );
        Ok(program)
    }
}

#[cfg(feature = "native")]
mod direct;
#[cfg(feature = "native")]
pub(crate) use direct::{Direct, Graphics};

#[derive(Args, Default)]
pub(crate) struct ExportOptions {
    /// Comma-separated targets (default all): opengl,vulkan,d3d,metal,webgpu
    #[arg(short, long)]
    target: Option<String>,
    /// Run this DXC executable to also produce D3D12 DXIL
    #[arg(long, value_name = "PATH")]
    dxc: Option<PathBuf>,
    /// Emit C++17 native API bindings under ff_NAME for each non-WebGPU target
    #[arg(long, value_name = "NAME")]
    cpp: Option<String>,
}
impl ExportOptions {
    pub fn config<'a>(&'a self, targets: &'a [Target], variants: bool) -> Export<'a> {
        Export {
            targets,
            variants,
            cpp: self.cpp.as_deref(),
            dxc: self.dxc.as_deref(),
        }
    }
    pub fn targets(&self) -> Result<Vec<Target>> {
        let requested = targets(self.target.as_deref().unwrap_or("all"))?;
        self.config(&requested, false).validate()?;
        Ok(requested)
    }
    #[cfg(feature = "native")]
    pub fn for_benchmark(&self, out: Option<&Path>) -> Result<Vec<Target>> {
        ensure!(
            out.is_some() || (self.target.is_none() && self.dxc.is_none() && self.cpp.is_none()),
            "Use --out DIR to export the measured schedule with --target, --cpp or --dxc"
        );
        self.targets()
    }
}
