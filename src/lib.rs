//! FFGPU: tensor, pixel and mesh expressions compiled to portable GPU programs.
mod ir;
mod parser;
pub use ir::{Data, Graph, Id, Optimizations, Shape, Shapes};
pub use parser::compile;
mod cpu;
pub use cpu::{compare, cpu, demo_data, parse_data};
mod plan;
pub use plan::{Plan, Schedule, Stage, plan};
mod shader;
pub use shader::{Kernel, lower};
mod backend;
mod dx12;
pub use backend::{Artifact, Target, translate};
#[cfg(feature = "native")]
mod gpu;
#[cfg(feature = "native")]
mod tune;
#[cfg(feature = "native")]
pub use gpu::{Backend, Gpu, Session, Timing};
#[cfg(feature = "native")]
pub use tune::{Comparison, GraphTrial, Options, Report, Trial, Tune};
mod cpp;
#[cfg(not(target_arch = "wasm32"))]
mod ffi;
mod package;
pub use package::{Export, Package};
mod program;
pub mod render;
pub mod scene;
pub use program::{
    AssetMap, Compiler, DEFAULT_SIZE, Kind, Program, default_scene_samples, targets,
};
#[cfg(feature = "native")]
mod runtime;
#[cfg(feature = "native")]
pub use runtime::{Device, Executable, Inputs, Output, Runtime};
#[cfg(all(target_arch = "wasm32", not(feature = "native")))]
mod wasm;
