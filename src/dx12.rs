//! Compact sidecar for the standalone Windows C++17 sample, generated only
//! with DXIL. All target hosts can instead consume the canonical manifest.
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::fmt::Write;

fn array(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("Expected a binding array")
}
fn binary(stage: &Value) -> Result<&str> {
    array(&stage["shaders"])?
        .iter()
        .find_map(|v| v["binary"].as_str())
        .context("Missing compiled DXIL shader")
}

pub(crate) fn commands(manifest: &Value) -> Result<String> {
    let output = &manifest["output"];
    let kind = manifest["kind"]
        .as_str()
        .context("Expected a program kind")?;
    let mut text = format!("FFGPU1 {kind}\n");
    match kind {
        "scene" => {} // The scene-specific indices contain the two variants.
        "render" => {
            let stages = &manifest["stages"];
            let inputs = array(&manifest["inputs"])?;
            writeln!(
                text,
                "{} {} {} {} {}",
                output["width"],
                output["height"],
                inputs.len(),
                binary(&stages[0])?,
                binary(&stages[1])?
            )?;
            for input in inputs {
                writeln!(text, "{}", input["binding"])?;
            }
        }
        "compute" => {
            let slots = array(&manifest["slot_bytes"])?;
            let inputs = array(&manifest["inputs"])?;
            let stages = array(&manifest["stages"])?;
            let shape = array(&output["shape"])?;
            write!(
                text,
                "{} {} {} {} {} {}",
                slots.len(),
                inputs.len(),
                stages.len(),
                output["slot"],
                output["bytes"],
                shape.len()
            )?;
            for d in shape {
                write!(text, " {d}")?;
            }
            text.push('\n');
            for size in slots {
                writeln!(text, "{size}")?;
            }
            for input in inputs {
                let slot = &input["slot"];
                if let Some(name) = input["name"].as_str() {
                    writeln!(text, "{slot} {name}")?;
                } else {
                    let values = array(&input["values"])?;
                    write!(text, "{slot} - {}", values.len())?;
                    // Preserve f32 literals exactly, including signed zero.
                    for value in values {
                        let f = value.as_f64().context("Expected a tensor literal")? as f32;
                        write!(text, " {}", f.to_bits())?;
                    }
                    text.push('\n');
                }
            }
            for stage in stages {
                let groups = &stage["dispatch"];
                let bindings = array(&stage["bindings"])?;
                writeln!(
                    text,
                    "{} {} {} {} {}",
                    binary(stage)?,
                    groups[0],
                    groups[1],
                    groups[2],
                    bindings.len()
                )?;
                for b in bindings {
                    writeln!(
                        text,
                        "{} {} {}",
                        b["slot"],
                        b["binding"],
                        u8::from(b["access"] == "read_write")
                    )?;
                }
            }
        }
        _ => bail!("Unknown program kind"),
    }
    Ok(text)
}
