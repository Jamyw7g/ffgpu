//! Keep user-facing examples, code comments, diagnostics and copied snippets in English.
//! Unicode identifiers and paths are still supported by the language.
use std::{fs, path::Path};

fn han(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff |
        0x20000..=0x2ffff | 0x30000..=0x323af)
}
fn check(path: &Path) {
    if path.is_dir() {
        for child in fs::read_dir(path).unwrap() {
            let child = child.unwrap();
            if !child.file_type().unwrap().is_symlink() {
                check(&child.path());
            }
        }
        return;
    }
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    if !matches!(
        ext,
        "" | "rs"
            | "h"
            | "hpp"
            | "cpp"
            | "mm"
            | "toml"
            | "json"
            | "gltf"
            | "c"
            | "swift"
            | "vert"
            | "frag"
            | "comp"
            | "mjs"
            | "js"
            | "html"
            | "css"
            | "metal"
            | "glsl"
            | "hlsl"
            | "wgsl"
            | "py"
            | "cmd"
            | "ps1"
            | "sh"
            | "ff"
            | "md"
    ) {
        return;
    }
    let source = fs::read_to_string(path).unwrap();
    let mut fenced = false;
    for (index, line) in source.lines().enumerate() {
        if ext == "md" && line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let found = if ext == "md" && !fenced {
            line.split('`').skip(1).step_by(2).any(|s| s.contains(han))
        } else {
            line.contains(han)
        };
        assert!(
            !found,
            "Unexpected Han text at {}:{}",
            path.display(),
            index + 1
        );
    }
}
#[test]
fn source_and_documentation_snippets_have_no_han_text() {
    for name in [
        "Cargo.toml",
        "build.rs",
        "src",
        "runtime",
        "include",
        "examples",
        "scripts",
        "site",
        "tests",
        "README.md",
        "README.en.md",
        "docs",
    ] {
        check(Path::new(name));
    }
}
