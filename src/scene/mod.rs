//! Portable 3D scenes with typed vertex and fragment expressions.
mod cpu;
mod export;
mod expr;
#[cfg(all(target_os = "macos", feature = "native"))]
pub(crate) mod gl;
#[cfg(feature = "native")]
mod gpu;
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "native")]
pub use native::NativeScene;
mod import;
mod mesh;
mod parser;
mod shader;

use crate::render::{RgbaImage, check_size};
use anyhow::{Context, Result, ensure};
pub use cpu::{Frame, PixelDiff};
use expr::{Graph, Program};
use glam::{Mat4, Vec3, Vec4};
#[cfg(feature = "native")]
pub use gpu::SceneSession;
use mesh::Mesh;
use serde::Serialize;
use std::{fs, path::Path, sync::Arc};

const MAX_LIGHTS: usize = 8;
const MAX_DRAWS: usize = 4096;
const MAX_VERTICES: usize = 4_000_000;
const MAX_INDICES: usize = 12_000_000;
const UNIFORM_ROWS: usize = 19 + MAX_LIGHTS * 2;
type Uniforms = [[f32; 4]; UNIFORM_ROWS];
type Texture = Arc<RgbaImage>;

#[derive(Debug, Clone)]
struct Material {
    color: Vec4,
    metal: f32,
    rough: f32,
    emission: Vec3,
    unlit: bool,
    blend: bool,
    cutoff: f32,
    normal_scale: f32,
    occlusion: f32,
    // Color, roughness/metallic, tangent normal, emission, occlusion.
    maps: [Option<Texture>; 5],
}
impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec4::new(0.78, 0.8, 0.85, 1.),
            metal: 0.,
            rough: 0.43,
            emission: Vec3::ZERO,
            unlit: false,
            blend: false,
            cutoff: 0.,
            normal_scale: 1.,
            occlusion: 1.,
            maps: Default::default(),
        }
    }
}

#[derive(Clone, Debug)]
struct Part {
    mesh: Arc<Mesh>,
    material: Material,
    transform: Mat4,
}
impl Part {
    fn new(mesh: Mesh) -> Self {
        Self {
            mesh: Arc::new(mesh),
            material: Default::default(),
            transform: Mat4::IDENTITY,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Camera {
    eye: Vec3,
    target: Vec3,
    up: Vec3,
    fov: f32,
    near: f32,
    far: f32,
    ortho: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            eye: Vec3::new(2.4, 1.6, 4.),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov: 38.,
            near: 0.05,
            far: 200.,
            ortho: 0.,
        }
    }
}
impl Camera {
    fn matrix(&self, aspect: f32) -> Result<Mat4> {
        let Self {
            eye,
            target,
            up,
            near,
            far,
            ortho,
            fov,
        } = *self;
        ensure!(
            near > 0. && far > near && fov > 0. && fov < 179. && ortho >= 0.,
            "Camera requires 0 < near < far, 0 < fov < 179 and ortho >= 0"
        );
        ensure!(
            (target - eye).cross(up).length_squared() > 1e-12,
            "Invalid camera direction. The view direction and up vector must be nonzero and nonparallel"
        );
        let view = glam::camera::rh::view::look_at_mat4(eye, target, up.normalize());
        let projection = if ortho > 0. {
            let y = ortho * 0.5;
            glam::camera::rh::proj::directx::orthographic(-y * aspect, y * aspect, -y, y, near, far)
        } else {
            glam::camera::rh::proj::directx::perspective(fov.to_radians(), aspect, near, far)
        };
        let vp = projection * view;
        ensure!(vp.is_finite(), "Camera matrix overflow");
        Ok(vp)
    }
}

#[derive(Clone, Copy, Debug)]
struct Light {
    vector: Vec3,
    point: bool,
    radiance: Vec3,
}

#[derive(Clone, Debug)]
struct Draw {
    #[cfg(feature = "native")]
    slot: usize,
    part: Part,
    vertex: Program,
    fragment: Program,
    write_depth: bool,
}

#[derive(Clone, Debug)]
pub struct Scene {
    size: [u32; 2],
    grid: u32,
    time: f32,
    camera: Camera,
    clear: Vec4,
    ambient: Vec3,
    lights: Vec<Light>,
    depth: bool,
    graph: Graph,
    draws: Vec<Draw>,
}

/// Static counts after loading models, resolving draw calls and pruning expressions.
#[derive(Clone, Debug, Serialize)]
pub struct SceneInfo {
    pub size: [u32; 2],
    pub samples_per_pixel: u32,
    pub raster_size: [u32; 2],
    pub draws: usize,
    pub triangles: usize,
    pub vertices: usize,
    pub lights: usize,
    pub depth: bool,
    pub textures: usize,
    pub shader_pairs: usize,
    pub custom_vertices: usize,
    pub custom_fragments: usize,
    pub folded: usize,
    pub common: usize,
}

impl Scene {
    pub fn compile(source: &str, root: &Path, width: u32, height: u32) -> Result<Self> {
        Self::compile_from(source, root, None, width, height)
    }
    pub(crate) fn compile_from(
        source: &str,
        root: &Path,
        files: Option<&crate::AssetMap>,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        check_size(width, height)?;
        let mut scene = Self {
            size: [width, height],
            grid: 1,
            time: 0.,
            camera: Camera::default(),
            clear: Vec4::new(0.075, 0.09, 0.13, 1.),
            ambient: Vec3::splat(0.35),
            lights: vec![],
            depth: true,
            graph: Graph::default(),
            draws: vec![],
        };
        parser::parse(&mut scene, source, root, files)?;
        ensure!(!scene.draws.is_empty(), "Empty scene. Try draw(sphere())");
        if scene.lights.is_empty() {
            scene.lights.push(Light {
                vector: Vec3::new(-0.45, 0.85, 0.6).normalize(),
                point: false,
                radiance: Vec3::new(3., 2.88, 2.7),
            });
        }
        scene.camera.matrix(width as f32 / height as f32)?;
        scene.sort_draws();
        Ok(scene)
    }

    pub fn load(path: &Path, width: u32, height: u32) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let src = if matches!(ext.as_str(), "obj" | "glb" | "gltf") {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Model path must be UTF-8")?;
            format!("draw({})", serde_json::to_string(name)?)
        } else {
            fs::read_to_string(path)
                .with_context(|| format!("Could not read {}", path.display()))?
        };
        Self::compile(&src, path.parent().unwrap_or(Path::new(".")), width, height)
            .with_context(|| format!("Scene {}", path.display()))
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Supersample the entire scene on a square grid. The returned color and
    /// depth textures retain their output dimensions, including for encode().
    pub fn set_aa(&mut self, samples: u32) -> Result<()> {
        let grid = crate::render::sample_grid(samples)?;
        let [w, h] = self.size.map(|n| n * grid);
        check_size(w, h).with_context(|| format!(
            "{samples} samples per pixel require a {w}×{h} raster. Use fewer samples or a smaller output"
        ))?;
        self.grid = grid;
        Ok(())
    }

    pub fn samples_per_pixel(&self) -> u32 {
        self.grid * self.grid
    }

    pub fn raster_size(&self) -> [u32; 2] {
        self.size.map(|n| n * self.grid)
    }
    /// True only when a live shader uses the time variable.
    pub fn uses_time(&self) -> bool {
        self.draws.iter().any(|d| {
            d.vertex.uses(&self.graph, expr::Attr::Time)
                || d.fragment.uses(&self.graph, expr::Attr::Time)
        })
    }
    pub fn set_time(&mut self, time: f32) -> Result<()> {
        ensure!(time.is_finite(), "time must be finite");
        self.time = time;
        Ok(())
    }
    pub fn set_camera(&mut self, eye: [f32; 3], target: [f32; 3]) -> Result<()> {
        let camera = Camera {
            eye: eye.into(),
            target: target.into(),
            ..self.camera
        };
        camera.matrix(self.size[0] as f32 / self.size[1] as f32)?;
        self.camera = camera;
        self.sort_draws();
        Ok(())
    }
    fn sort_draws(&mut self) {
        // Opaque draws stay in source order. Transparent draws use a stable far-to-near order.
        let forward = (self.camera.target - self.camera.eye).normalize();
        let distance =
            |d: &Draw| forward.dot(d.part.transform.transform_point3(d.part.mesh.center));
        self.draws.sort_by(|a, b| {
            let (x, y) = (a.part.material.blend, b.part.material.blend);
            if x && y {
                distance(b).total_cmp(&distance(a))
            } else {
                x.cmp(&y)
            }
        });
    }
    fn uniforms(&self, d: &Draw) -> Uniforms {
        let mut data = [[0.; 4]; UNIFORM_ROWS];
        let [w, h] = self.size;
        let m = &d.part.material;
        let model = d.part.transform;
        data[..4].copy_from_slice(&model.to_cols_array_2d());
        data[4..8].copy_from_slice(&model.inverse().transpose().to_cols_array_2d());
        data[8..12].copy_from_slice(
            &self
                .camera
                .matrix(w as f32 / h as f32)
                .unwrap()
                .to_cols_array_2d(),
        );
        data[12] = self.camera.eye.extend(self.time).to_array();
        data[13] = m.color.to_array();
        data[14] = [m.metal, m.rough, m.cutoff, f32::from(m.unlit)];
        data[15] = m.emission.extend(0.).to_array();
        data[16] = self.ambient.extend(self.lights.len() as f32).to_array();
        for (i, l) in self.lights.iter().enumerate() {
            data[17 + i] = l.vector.extend(f32::from(l.point)).to_array();
            data[17 + MAX_LIGHTS + i] = l.radiance.extend(0.).to_array();
        }
        data[UNIFORM_ROWS - 1] = [
            m.normal_scale,
            m.occlusion,
            d.part.transform.determinant().signum(),
            0.,
        ];
        data[UNIFORM_ROWS - 2] = (self.camera.eye - self.camera.target)
            .normalize()
            .extend(f32::from(self.camera.ortho > 0.))
            .to_array();
        data
    }
}

// UI colors and the color target are sRGB. Lighting operates on linear values.
fn to_linear(c: Vec3) -> Vec3 {
    Vec3::from_array(c.to_array().map(|x| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }))
}
fn to_srgb(c: Vec3) -> Vec3 {
    Vec3::from_array(c.to_array().map(|x| {
        if x == 1. {
            1.
        } else if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    }))
}
