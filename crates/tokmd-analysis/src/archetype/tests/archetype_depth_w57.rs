//! W57 depth tests for analysis archetype module.

use crate::archetype::detect_archetype;
use anyhow::Context as _;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};
fn export_with_paths(paths: &[&str]) -> ExportData {
    let rows = paths
        .iter()
        .map(|p| FileRow {
            path: (*p).to_string(),
            module: "(root)".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes: 10,
            tokens: 2,
        })
        .collect();
    ExportData {
        rows,
        module_roots: vec!["crates".to_string()],
        module_depth: 2,
        children: ChildIncludeMode::Separate,
    }
}

#[test]
fn nextjs_detected_with_js_config() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.js", "pages/index.tsx"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Next.js app");
    Ok(())
}

#[test]
fn nextjs_detected_with_mjs_config() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.mjs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Next.js app");
    Ok(())
}

#[test]
fn nextjs_detected_with_ts_config() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.ts"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Next.js app");
    Ok(())
}

#[test]
fn nextjs_not_detected_without_package_json() {
    let e = export_with_paths(&["next.config.js"]);
    assert!(detect_archetype(&e).is_none());
}

#[test]
fn rust_cli_workspace_with_main_rs() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/core/src/lib.rs", "src/main.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Rust workspace (CLI)");
    Ok(())
}

#[test]
fn rust_cli_workspace_with_bin_dir() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/cli/src/bin/app.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.kind.contains("CLI"));
    Ok(())
}

#[test]
fn rust_library_workspace_no_cli() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/core/src/lib.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Rust workspace");
    assert!(!a.kind.contains("CLI"));
    Ok(())
}

#[test]
fn python_package_detected() -> anyhow::Result<()> {
    let e = export_with_paths(&["pyproject.toml", "src/mylib/__init__.py"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Python package");
    Ok(())
}

#[test]
fn node_package_detected() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "src/index.js"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Node package");
    Ok(())
}

#[test]
fn rust_workspace_uses_packages_dir() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "packages/core/src/lib.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Rust workspace");
    Ok(())
}

#[test]
fn containerized_service_detected() -> anyhow::Result<()> {
    let e = export_with_paths(&["Dockerfile", "k8s/deployment.yaml", "src/main.go"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Containerized service");
    Ok(())
}

#[test]
fn containerized_service_with_kubernetes_dir() -> anyhow::Result<()> {
    let e = export_with_paths(&["Dockerfile", "kubernetes/service.yaml"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Containerized service");
    Ok(())
}

#[test]
fn iac_project_with_tf_file() -> anyhow::Result<()> {
    let e = export_with_paths(&["main.tf", "variables.tf"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Infrastructure as code");
    Ok(())
}

#[test]
fn iac_project_with_terraform_dir() -> anyhow::Result<()> {
    let e = export_with_paths(&["terraform/main.tf"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Infrastructure as code");
    Ok(())
}

#[test]
fn rust_workspace_evidence_includes_cargo_toml() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/foo/src/lib.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.evidence.contains(&"Cargo.toml".to_string()));
    Ok(())
}

#[test]
fn rust_workspace_evidence_includes_workspace_dir() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/foo/src/lib.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(
        a.evidence
            .iter()
            .any(|e| e.starts_with("crates/") || e.starts_with("packages/"))
    );
    Ok(())
}

#[test]
fn nextjs_evidence_includes_config_file() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.js"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.evidence.iter().any(|e| e.contains("next.config")));
    Ok(())
}

#[test]
fn containerized_evidence_includes_dockerfile() -> anyhow::Result<()> {
    let e = export_with_paths(&["Dockerfile", "k8s/pod.yaml"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.evidence.contains(&"Dockerfile".to_string()));
    Ok(())
}

#[test]
fn rust_workspace_takes_priority_over_node() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/foo/src/lib.rs", "package.json"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.kind.contains("Rust workspace"));
    Ok(())
}

#[test]
fn nextjs_takes_priority_over_plain_node() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.js", "src/index.js"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Next.js app");
    Ok(())
}

#[test]
fn rust_workspace_takes_priority_over_containerized() -> anyhow::Result<()> {
    let e = export_with_paths(&[
        "Cargo.toml",
        "crates/api/src/main.rs",
        "Dockerfile",
        "k8s/deployment.yaml",
    ]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.kind.contains("Rust workspace"));
    Ok(())
}

#[test]
fn containerized_takes_priority_over_python() -> anyhow::Result<()> {
    let e = export_with_paths(&["Dockerfile", "k8s/deploy.yaml", "pyproject.toml"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert_eq!(a.kind, "Containerized service");
    Ok(())
}

#[test]
fn detection_is_deterministic_across_runs() -> anyhow::Result<()> {
    let paths = &[
        "Cargo.toml",
        "crates/a/src/lib.rs",
        "crates/b/src/lib.rs",
        "package.json",
        "next.config.js",
        "Dockerfile",
        "k8s/pod.yaml",
    ];
    let e = export_with_paths(paths);
    let first = detect_archetype(&e).context("expected an archetype")?;
    for _ in 0..10 {
        let again = detect_archetype(&e).context("expected an archetype")?;
        assert_eq!(first.kind, again.kind);
        assert_eq!(first.evidence, again.evidence);
    }
    Ok(())
}

#[test]
fn empty_export_returns_none() {
    let e = export_with_paths(&[]);
    assert!(detect_archetype(&e).is_none());
}

#[test]
fn generic_files_return_none() {
    let e = export_with_paths(&["README.md", "LICENSE", "src/lib.rs"]);
    assert!(detect_archetype(&e).is_none());
}

#[test]
fn archetype_serde_roundtrip_json() -> anyhow::Result<()> {
    let e = export_with_paths(&["Cargo.toml", "crates/foo/src/lib.rs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    let json = serde_json::to_string(&a)?;
    let back: tokmd_analysis_types::Archetype = serde_json::from_str(&json)?;
    assert_eq!(a.kind, back.kind);
    assert_eq!(a.evidence, back.evidence);
    Ok(())
}

#[test]
fn archetype_serde_roundtrip_nextjs() -> anyhow::Result<()> {
    let e = export_with_paths(&["package.json", "next.config.mjs"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    let json = serde_json::to_string_pretty(&a)?;
    let back: tokmd_analysis_types::Archetype = serde_json::from_str(&json)?;
    assert_eq!(a.kind, back.kind);
    assert_eq!(a.evidence, back.evidence);
    Ok(())
}

#[test]
fn archetype_serde_roundtrip_containerized() -> anyhow::Result<()> {
    let e = export_with_paths(&["Dockerfile", "k8s/svc.yaml"]);
    let a = detect_archetype(&e).context("expected an archetype")?;
    let json = serde_json::to_string(&a)?;
    let back: tokmd_analysis_types::Archetype = serde_json::from_str(&json)?;
    assert_eq!(a.kind, back.kind);
    Ok(())
}

#[test]
fn backslash_paths_are_normalised() -> anyhow::Result<()> {
    let mut e = export_with_paths(&["Cargo.toml"]);
    e.rows.push(FileRow {
        path: r"crates\core\src\lib.rs".to_string(),
        module: "(root)".to_string(),
        lang: "Rust".to_string(),
        kind: FileKind::Parent,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    });
    let a = detect_archetype(&e).context("expected an archetype")?;
    assert!(a.kind.contains("Rust workspace"));
    Ok(())
}

#[test]
fn child_rows_are_ignored_during_detection() {
    let mut e = export_with_paths(&["README.md"]);
    e.rows.push(FileRow {
        path: "Cargo.toml".to_string(),
        module: "(root)".to_string(),
        lang: "TOML".to_string(),
        kind: FileKind::Child,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    });
    e.rows.push(FileRow {
        path: "crates/core/src/lib.rs".to_string(),
        module: "(root)".to_string(),
        lang: "Rust".to_string(),
        kind: FileKind::Child,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    });
    assert!(detect_archetype(&e).is_none());
}
