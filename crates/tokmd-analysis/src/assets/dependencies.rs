//! Lockfile selection and format-specific dependency counts.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use tokmd_analysis_types::{DependencyReport, LockfileReport};

use super::asset_path;

/// Build dependency lockfile summary from detected lockfile paths.
pub(crate) fn build_dependency_report(root: &Path, files: &[PathBuf]) -> Result<DependencyReport> {
    dependency_report_with(files, |rel| std::fs::read_to_string(root.join(rel)))
}

fn dependency_report_with(
    files: &[PathBuf],
    mut read: impl FnMut(&Path) -> std::io::Result<String>,
) -> Result<DependencyReport> {
    let mut lockfiles: Vec<LockfileReport> = Vec::new();

    for rel in files {
        let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
        // The walk also contains sources and binary assets. Decide whether
        // there is a parser before joining paths or opening anything.
        let (kind, count): (&str, fn(&str) -> usize) = match name {
            "Cargo.lock" => ("cargo", count_cargo_lock),
            "package-lock.json" => ("npm", count_package_lock),
            "pnpm-lock.yaml" => ("pnpm", count_pnpm_lock),
            "yarn.lock" => ("yarn", count_yarn_lock),
            "go.sum" => ("go", count_go_sum),
            "Gemfile.lock" => ("bundler", count_gemfile_lock),
            _ => continue,
        };
        lockfiles.push(LockfileReport {
            path: asset_path(rel)?.into_owned(),
            kind: kind.to_string(),
            dependencies: read(rel).as_deref().map_or(0, count),
        });
    }

    let total = lockfiles.iter().map(|l| l.dependencies).sum();
    Ok(DependencyReport { total, lockfiles })
}

fn count_cargo_lock(content: &str) -> usize {
    content.matches("[[package]]").count()
}

fn count_package_lock(content: &str) -> usize {
    let parsed: serde_json::Value = match serde_json::from_str(content) {
        Ok(v) => v,
        Err(_) => return 0,
    };
    if let Some(packages) = parsed.get("packages").and_then(|v| v.as_object()) {
        let mut count = packages.len();
        if packages.contains_key("") {
            count = count.saturating_sub(1);
        }
        return count;
    }
    parsed
        .get("dependencies")
        .and_then(|v| v.as_object())
        .map(|o| o.len())
        .unwrap_or(0)
}

fn count_pnpm_lock(content: &str) -> usize {
    content
        .lines()
        .filter(|line| line.trim_start().starts_with("/") && line.contains(':'))
        .count()
}

fn count_yarn_lock(content: &str) -> usize {
    content
        .lines()
        .filter(|line| {
            let line = line.trim();
            !line.is_empty() && !line.starts_with('#') && !line.starts_with("version")
        })
        .filter(|line| !line.starts_with("  ") && line.ends_with(':'))
        .count()
}

fn count_go_sum(content: &str) -> usize {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let module = match parts.next() {
            Some(v) => v,
            None => continue,
        };
        let version = match parts.next() {
            Some(v) => v,
            None => continue,
        };
        if version.ends_with("/go.mod") {
            continue;
        }
        seen.insert(format!("{}@{}", module, version));
    }
    seen.len()
}

fn count_gemfile_lock(content: &str) -> usize {
    let mut count = 0usize;
    let mut in_specs = false;
    for line in content.lines() {
        if line.trim() == "specs:" {
            in_specs = true;
            continue;
        }
        if in_specs {
            if line.trim().is_empty() || !line.starts_with("    ") {
                if !line.starts_with("    ") {
                    in_specs = false;
                }
                continue;
            }
            if line.contains('(') {
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod read_tests {
    use super::*;

    #[test]
    fn dependency_reads_are_limited_to_supported_lockfiles() -> Result<()> {
        let files = [
            "main.rs",
            "app/Cargo.lock",
            "Cargo.lock.bak",
            "src/config.json",
            "package-lock.json",
            "assets/icon.png",
            "lib/pnpm-lock.yaml",
            "yarn.lock",
            "Gemfile",
            "go.sum",
            "old/yarn.lock/notes",
            "Gemfile.lock",
            "unknown.lock",
        ]
        .map(PathBuf::from);
        let mut reads = Vec::new();
        let report = dependency_report_with(&files, |path| {
            reads.push(path.to_owned());
            if path == Path::new("app/Cargo.lock") {
                Ok(String::from("[[package]]\nname = \"one\""))
            } else {
                Err(std::io::ErrorKind::NotFound.into())
            }
        })?;
        assert_eq!(
            reads,
            [
                "app/Cargo.lock",
                "package-lock.json",
                "lib/pnpm-lock.yaml",
                "yarn.lock",
                "go.sum",
                "Gemfile.lock"
            ]
            .map(PathBuf::from)
        );
        let counts: Vec<_> = report
            .lockfiles
            .iter()
            .map(|row| (row.kind.as_str(), row.dependencies))
            .collect();
        assert_eq!(
            counts,
            [
                ("cargo", 1),
                ("npm", 0),
                ("pnpm", 0),
                ("yarn", 0),
                ("go", 0),
                ("bundler", 0)
            ]
        );
        assert_eq!(report.total, 1);
        Ok(())
    }
}
