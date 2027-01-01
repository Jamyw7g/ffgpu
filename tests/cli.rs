#![cfg(feature = "native")]
use serde_json::Value;
use std::{fs, process::Command};

fn ffgpu() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ffgpu"))
}
#[test]
fn cli_accepts_familiar_array_formulas() {
    let result = ffgpu()
        .args([
            "eval",
            "relu(x @ w + b)",
            "--device",
            "cpu",
            "--data",
            r#"{"x":[[1,2]],"w":[[2,1],[1,-1]],"b":[0,0]}"#,
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(json["shape"], serde_json::json!([1, 2]));
    assert_eq!(json["values"], serde_json::json!([4., 0.]));
    let result = ffgpu()
        .args([
            "eval",
            "x=input(2,3)\ny=input(4,1)\nx @ y",
            "--device",
            "cpu",
        ])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(
        message.contains("3:3") && message.contains("inner dimensions do not match"),
        "{message}"
    );
}
#[test]
fn package_has_bindings_and_all_variants() {
    let out = std::env::temp_dir().join(format!("ffgpu-cli-{}", std::process::id()));
    let result = ffgpu()
        .args(["build", "examples/linear.ff", "--variants", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(result.status.success());
    let spec: Value =
        serde_json::from_slice(&fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(spec["stages"].as_array().unwrap().len(), 1);
    let stage = &spec["stages"][0];
    let bindings = stage["bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 4);
    assert_eq!(bindings[3]["slot"], spec["output"]["slot"]);
    assert_eq!(bindings[3]["access"], "read_write");
    let choices = stage["alternatives"].as_array().unwrap();
    assert!(choices.iter().any(|c| c["name"] == stage["baseline"]));
    for candidate in std::iter::once(stage).chain(choices) {
        let shaders = candidate["shaders"].as_array().unwrap();
        assert_eq!(shaders.len(), 5);
        for shader in shaders {
            let bytes = fs::read(out.join(shader["file"].as_str().unwrap())).unwrap();
            assert!(!bytes.is_empty());
            match shader["target"].as_str().unwrap() {
                "metal" => assert!(String::from_utf8_lossy(&bytes).contains("[[buffer(3)]]")),
                "d3d" => assert!(String::from_utf8_lossy(&bytes).contains("register(u3)")),
                "opengl" => assert!(bytes.starts_with(b"#version 430")),
                "webgpu" => assert!(String::from_utf8_lossy(&bytes).contains("@binding(3)")),
                "vulkan" => assert!(bytes.starts_with(&[3, 2, 35, 7])),
                _ => panic!(),
            }
        }
    }
    fs::remove_dir_all(out).unwrap();
}
