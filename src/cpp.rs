//! Optional native command encoders. The compiler owns the manifest here.
//! All target-specific slots and entry points come from shader translation.
use crate::{Target, package::Destination};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::fmt::Write;

pub(crate) fn validate(name: &str, targets: &[Target]) -> Result<()> {
    ensure!(
        name.len() <= 80
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            && !name.contains("__"),
        "Expected a C++ module name of 1 to 80 ASCII letters, digits or single underscores, starting with a letter"
    );
    ensure!(
        targets.iter().any(|&t| t != Target::WebGPU),
        "WebGPU already exports program.mjs. Select a native target to use --cpp"
    );
    Ok(())
}

fn list(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .context("Expected a resource list")
}

fn shader<'a>(stage: &'a Value, api: &str) -> Result<&'a Value> {
    list(&stage["shaders"])?
        .iter()
        .find(|v| v["target"] == api)
        .with_context(|| format!("Missing shader for {api}"))
}

// Emit shader bytes once. The runtime never has to discover a file, entry point
// or binding by parsing JSON. Large model assets stay in their binary files.
fn embed(out: &Destination<'_>, h: &mut String, info: &Value, id: &str) -> Result<String> {
    let file = info.get("binary").unwrap_or(&info["file"]);
    let path = file.as_str().context("Missing shader filename")?;
    let data = out.read(path)?;
    let binary = path.ends_with(".spv") || path.ends_with(".dxil");
    if binary {
        let (words, rest) = data.as_chunks::<4>();
        ensure!(rest.is_empty(), "Unaligned binary shader");
        writeln!(h, "inline constexpr std::uint32_t {id}[] = {{")?;
        for line in words.chunks(8) {
            h.push_str("    ");
            for &word in line {
                write!(h, "0x{:08x}u,", u32::from_le_bytes(word))?;
            }
            h.push('\n');
        }
        h.push_str("};\n");
    } else {
        let source = std::str::from_utf8(&data)?;
        // Keep individual literals below MSVC's size limit. Fall back to bytes
        // for larger shaders and for any source containing the delimiter.
        if source.len() <= 12_000 && !source.contains(")ff_shader\"") && !source.contains('\r') {
            writeln!(
                h,
                "inline constexpr char {id}[] = R\"ff_shader({source})ff_shader\";"
            )?;
        } else {
            writeln!(h, "inline constexpr unsigned char {id}[] = {{")?;
            for line in data.chunks(24) {
                h.push_str("    ");
                for byte in line {
                    write!(h, "{byte},")?;
                }
                h.push('\n');
            }
            h.push_str("0};\n");
        }
    }
    let profile = info["profile"].as_str().unwrap_or("");
    Ok(format!(
        "Shader{{{file}, {}, \"{profile}\", {id}, {}, {binary}}}",
        info["entry"],
        data.len()
    ))
}

fn shape(dims: &Value) -> Result<String> {
    Ok(format!(
        "Shape{{{}, {{{}}}}}",
        list(dims)?.len(),
        csv(dims)?
    ))
}
fn csv(value: &Value) -> Result<String> {
    Ok(list(value)?
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", "))
}
fn f32_literal(value: &Value) -> Result<String> {
    let v = value
        .as_f64()
        .context("Expected a floating-point constant")? as f32;
    ensure!(v.is_finite(), "Non-finite constant");
    Ok(format!("{v:?}f"))
}

fn compute(out: &Destination<'_>, h: &mut String, m: &Value, api: &str) -> Result<()> {
    writeln!(
        h,
        "struct Shape {{ unsigned rank; std::array<unsigned, {}> dims; }};",
        crate::ir::MAX_RANK
    )?;
    h.push_str(
        r#"struct Input {
    const char* name; unsigned slot; Shape shape;
    const float* literal; std::size_t count;
};
struct Binding { unsigned index, slot; std::size_t bytes; bool writable; };
struct Kernel {
    Shader shader;
    const Binding* bindings; std::size_t binding_count;
    std::array<unsigned, 3> groups, workgroup;
    const unsigned* shared_bytes; std::size_t shared_count;
};
"#,
    );
    let slots = &m["slot_bytes"];
    writeln!(
        h,
        "inline constexpr std::array<std::size_t, {}> slot_bytes{{{}}};",
        list(slots)?.len(),
        csv(slots)?
    )?;
    let result = &m["output"];
    writeln!(
        h,
        "inline constexpr unsigned output_slot = {};",
        result["slot"]
    )?;
    writeln!(
        h,
        "inline constexpr std::size_t output_bytes = {};",
        result["bytes"]
    )?;
    writeln!(
        h,
        "inline constexpr auto output_shape = {};",
        shape(&result["shape"])?
    )?;
    let inputs = list(&m["inputs"])?;
    let mut entries = String::new();
    for (i, input) in inputs.iter().enumerate() {
        let (name, literal) = if let Some(values) = input.get("values") {
            writeln!(h, "inline constexpr float literal_{i}[] = {{")?;
            for line in list(values)?.chunks(10) {
                for value in line {
                    write!(h, "{}, ", f32_literal(value)?)?;
                }
                h.push('\n');
            }
            h.push_str("};\n");
            ("nullptr".to_string(), format!("literal_{i}"))
        } else {
            (input["name"].to_string(), "nullptr".into())
        };
        let count = list(&input["shape"])?
            .iter()
            .map(|d| d.as_u64().unwrap())
            .product::<u64>();
        writeln!(
            entries,
            "    Input{{{name}, {}, {}, {literal}, {count}}},",
            input["slot"],
            shape(&input["shape"])?
        )?;
    }
    writeln!(
        h,
        "inline constexpr std::array<Input, {}> inputs{{\n{entries}}};",
        inputs.len()
    )?;
    let stages = list(&m["stages"])?;
    entries.clear();
    for (i, stage) in stages.iter().enumerate() {
        let code = embed(out, h, shader(stage, api)?, &format!("cs_{i}"))?;
        let bindings = list(&stage["bindings"])?;
        writeln!(
            h,
            "inline constexpr std::array<Binding, {}> bindings_{i}{{",
            bindings.len()
        )?;
        for b in bindings {
            writeln!(
                h,
                "    Binding{{{}, {}, {}, {}}},",
                b["binding"],
                b["slot"],
                b["bytes"],
                b["access"] == "read_write"
            )?;
        }
        h.push_str("};\n");
        let shared = &stage["metal_threadgroup_bytes"];
        writeln!(
            h,
            "inline constexpr std::array<unsigned, {}> shared_{i}{{{}}};",
            list(shared)?.len(),
            csv(shared)?
        )?;
        writeln!(
            entries,
            "    Kernel{{{code}, bindings_{i}.data(), bindings_{i}.size(), {{{}}}, {{{}}}, shared_{i}.data(), shared_{i}.size()}},",
            csv(&stage["dispatch"])?,
            csv(&stage["workgroup"])?
        )?;
    }
    writeln!(
        h,
        "inline constexpr std::array<Kernel, {}> kernels{{\n{entries}}};",
        stages.len()
    )?;
    Ok(())
}

fn pair(
    out: &Destination<'_>,
    h: &mut String,
    stages: &Value,
    api: &str,
    id: &str,
) -> Result<String> {
    let vertex = shader(&stages[0], api)?;
    let fragment = shader(&stages[1], api)?;
    let vs = embed(out, h, vertex, &format!("vs_{id}"))?;
    let fs = embed(out, h, fragment, &format!("fs_{id}"))?;
    let samplers = (0..6)
        .map(|n| {
            fragment["samplers"]
                .get(n.to_string())
                .map_or_else(|| "nullptr".into(), Value::to_string)
        })
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!("Pair{{{vs}, {fs}, {{{samplers}}}}}"))
}

fn graphics(
    out: &Destination<'_>,
    h: &mut String,
    m: &Value,
    api: &str,
    scene: bool,
) -> Result<()> {
    let size = &m["output"];
    writeln!(
        h,
        "inline constexpr unsigned width = {}, height = {}, samples_per_pixel = {};",
        size["width"], size["height"], m["samples_per_pixel"]
    )?;
    h.push_str("struct Pair { Shader vertex, fragment; std::array<const char*, 6> samplers; };\n");
    if !scene {
        let code = pair(out, h, &m["stages"], api, "picture")?;
        writeln!(h, "inline constexpr auto picture = {code};")?;
        let images = list(&m["inputs"])?;
        h.push_str("struct ImageInput { const char* name; unsigned binding; };\n");
        writeln!(
            h,
            "inline constexpr std::array<ImageInput, {}> inputs{{",
            images.len()
        )?;
        for image in images {
            writeln!(
                h,
                "    ImageInput{{{}, {}}},",
                image["name"], image["binding"]
            )?;
        }
        h.push_str("};\n");
        return Ok(());
    }
    let resolve = &m["resolve"];
    let high = if resolve.is_null() { size } else { resolve };
    writeln!(
        h,
        "inline constexpr unsigned raster_width = {}, raster_height = {};",
        high["width"], high["height"]
    )?;
    writeln!(
        h,
        "inline constexpr bool needs_resolve = {}, depth_test = {};",
        !resolve.is_null(),
        m["depth"]["compare"] == "less"
    )?;
    let clear = list(&size["clear"])?
        .iter()
        .map(f32_literal)
        .collect::<Result<Vec<_>>>()?;
    writeln!(
        h,
        "inline constexpr std::array<float, 4> clear_color{{{}}};",
        clear.join(", ")
    )?;
    writeln!(
        h,
        "inline constexpr unsigned vertex_stride = {}, uniform_bytes = {};",
        m["geometry"]["stride"], m["uniform"]["bytes"]
    )?;
    // An engine can patch the per-draw constants without loading manifest.json.
    h.push_str("namespace uniform_offsets {\n");
    for (name, offset) in m["uniform"]["offsets"]
        .as_object()
        .context("Missing uniform offsets")?
    {
        writeln!(h, "inline constexpr unsigned {name} = {offset};")?;
    }
    h.push_str("} // namespace uniform_offsets\n");
    h.push_str("struct Attribute { unsigned location, offset, components; };\n");
    let attrs = list(&m["geometry"]["attributes"])?;
    writeln!(
        h,
        "inline constexpr std::array<Attribute, {}> attributes{{",
        attrs.len()
    )?;
    for attr in attrs {
        let components = attr["format"]
            .as_str()
            .and_then(|s| s.strip_prefix("float32x"))
            .context("Unsupported attribute format")?;
        writeln!(
            h,
            "    Attribute{{{}, {}, {components}}},",
            attr["shaderLocation"], attr["offset"]
        )?;
    }
    h.push_str("};\n");
    let pairs = list(&m["programs"])?;
    let mut codes = String::new();
    for (i, p) in pairs.iter().enumerate() {
        writeln!(
            codes,
            "    {},",
            pair(out, h, &p["stages"], api, &i.to_string())?
        )?;
    }
    writeln!(
        h,
        "inline constexpr std::array<Pair, {}> programs{{\n{codes}}};",
        pairs.len()
    )?;
    if !resolve.is_null() {
        let code = pair(out, h, &resolve["stages"], api, "resolve")?;
        writeln!(h, "inline constexpr auto resolve_program = {code};")?;
    } else {
        writeln!(h, "inline constexpr Pair resolve_program{{}};")?;
    }
    h.push_str(r#"struct Mesh { const char* vertices; const char* indices; unsigned vertex_count, index_count; };
struct Texture { const char* file; unsigned width, height; };
struct Draw {
    unsigned program, mesh; const char* uniform; bool blend, depth_write;
    std::array<int, 5> textures; // Textures at bindings 1..5, or -1 for unused slots.
};
"#);
    let meshes = list(&m["meshes"])?;
    writeln!(
        h,
        "inline constexpr std::array<Mesh, {}> meshes{{",
        meshes.len()
    )?;
    for item in meshes {
        writeln!(
            h,
            "    Mesh{{{}, {}, {}, {}}},",
            item["vertices"], item["indices"], item["vertex_count"], item["index_count"]
        )?;
    }
    h.push_str("};\n");
    let textures = list(&m["textures"])?;
    writeln!(
        h,
        "inline constexpr std::array<Texture, {}> textures{{",
        textures.len()
    )?;
    for item in textures {
        writeln!(
            h,
            "    Texture{{{}, {}, {}}},",
            item["file"], item["width"], item["height"]
        )?;
    }
    h.push_str("};\n");
    let draws = list(&m["draws"])?;
    writeln!(
        h,
        "inline constexpr std::array<Draw, {}> draws{{",
        draws.len()
    )?;
    for d in draws {
        let mut maps = [-1i64; 5];
        for t in list(&d["textures"])? {
            maps[t["binding"].as_u64().unwrap() as usize - 1] = t["texture"].as_i64().unwrap();
        }
        let textures = maps.map(|n| n.to_string()).join(", ");
        writeln!(
            h,
            "    Draw{{{}, {}, {}, {}, {}, {{{textures}}}}},",
            d["program"], d["mesh"], d["uniform"], d["blend"], d["depth_write"]
        )?;
    }
    h.push_str("};\n");
    Ok(())
}

pub(crate) fn generate(
    out: &mut Destination<'_>,
    manifest: &Value,
    targets: &[Target],
    name: &str,
) -> Result<Value> {
    let mut headers = serde_json::json!({});
    let kind = manifest["kind"].as_str().context("Unknown program kind")?;
    macro_rules! template {
        ($api:literal) => {{
            let commands = match kind {
                "compute" => include_str!(concat!("../runtime/native/", $api, "_compute.hpp")),
                "render" => include_str!(concat!("../runtime/native/", $api, "_render.hpp")),
                "scene" => include_str!(concat!("../runtime/native/", $api, "_scene.hpp")),
                _ => bail!("Unsupported program kind"),
            };
            (
                $api,
                include_str!(concat!("../runtime/native/", $api, ".hpp")),
                commands,
            )
        }};
    }
    for &target in targets {
        let (api, support, commands) = match target {
            Target::Metal => template!("metal"),
            Target::Vulkan => template!("vulkan"),
            Target::OpenGL => template!("opengl"),
            Target::D3D => template!("d3d"),
            Target::WebGPU => continue,
        };
        let mut h = String::from(
            "// Generated by FFGPU. C++17. No FFGPU runtime or JSON parser required.\n#pragma once\n#include <array>\n#include <cstddef>\n#include <cstdint>\n",
        );
        h.push_str(match target {
            Target::Metal => "#import <Metal/Metal.h>\n",
            Target::OpenGL => "// Include your OpenGL loader before this header.\n",
            Target::Vulkan => "#include <vulkan/vulkan.h>\n",
            Target::D3D => "#include <d3d12.h>\n",
            Target::WebGPU => unreachable!(),
        });
        writeln!(h, "\nnamespace ff_{name}::{api} {{")?;
        h.push_str(
            r#"struct Shader {
    const char* file;
    const char* entry;
    const char* profile;
    const void* code;
    std::size_t bytes;
    bool binary;
    const char* text() const { return binary ? nullptr : static_cast<const char*>(code); }
};
"#,
        );
        match kind {
            "compute" => compute(out, &mut h, manifest, api)?,
            "render" | "scene" => graphics(out, &mut h, manifest, api, kind == "scene")?,
            _ => bail!("Unsupported program kind"),
        };
        writeln!(h, "\n{support}")?;
        if target == Target::OpenGL && kind != "compute" {
            h.push_str(include_str!("../runtime/native/opengl_graphics.hpp"));
        }
        h.push_str(commands);
        if target == Target::OpenGL && kind == "scene" {
            h.push_str(include_str!("../runtime/native/opengl_resolve.hpp"));
        }
        writeln!(h, "}} // namespace ff_{name}::{api}")?;
        let file = format!("{name}.{api}.hpp");
        out.write(&file, h)?;
        headers[api] = Value::String(file);
    }
    Ok(headers)
}
