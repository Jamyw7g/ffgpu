//! The compiler-only CLI and the native CLI share the same language switch.
use std::process::Command;

fn output(args: &[&str]) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_ffgpu"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn has_han(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x3400..=0x9fff))
}

#[test]
fn help_defaults_to_english_and_can_switch_per_command() {
    assert_eq!(output(&["--help"]), output(&["--lang", "en", "--help"]));
    let zh = output(&["--lang", "zh", "--help"]);
    assert!(has_han(&zh) && zh.contains("compile") && !zh.contains("Usage:"));
    let commands: &[&str] = if cfg!(feature = "native") {
        &["compile", "check", "run", "eval", "view", "bench", "info"]
    } else {
        &["compile", "check"]
    };
    for &command in commands {
        let en = output(&[command, "--help"]);
        let zh = output(&[command, "--lang=zh", "--help"]);
        assert!(!has_han(&en) && en.contains("Usage:"));
        assert!(has_han(&zh) && !zh.contains("Options:"));
        assert_eq!(zh, output(&["--lang", "zh", "help", command]));
        for option in en
            .split_whitespace()
            .filter(|token| token.starts_with("--"))
        {
            assert!(zh.contains(option), "Missing option {option} for {command}");
        }
    }
}

#[test]
fn summaries_are_localized_but_json_is_stable() {
    for path in [
        "examples/affine.ff",
        "examples/guide/sky.ff",
        "examples/guide/rim.ff",
    ] {
        assert!(!has_han(&output(&["check", path])));
        assert!(has_han(&output(&["--lang", "zh", "check", path])));
        let json = output(&["check", path, "--json"]);
        assert_eq!(json, output(&["check", path, "--lang", "zh", "--json"]));
        assert!(serde_json::from_str::<serde_json::Value>(&json).is_ok());
    }
}

#[cfg(feature = "native")]
#[test]
fn standalone_viewers_embed_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.html");
    for (lang, tag) in [("en", "en"), ("zh", "zh-Hans")] {
        output(&[
            "--lang",
            lang,
            "view",
            "examples/guide/rim.ff",
            "--size",
            "96x54",
            "--aa",
            "1",
            "-o",
            path.to_str().unwrap(),
        ]);
        let html = std::fs::read_to_string(&path).unwrap();
        assert!(html.contains(&format!(r#"<html lang="{tag}">"#)));
        assert!(html.contains(include_str!("../examples/viewer.mjs")));
        assert!(html.contains("Simplified Chinese") && has_han(&html));
        assert!(!html.contains("/*VIEWER_LABELS*/"));
    }
}
