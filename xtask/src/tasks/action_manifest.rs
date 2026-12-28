use anyhow::{Context, Result, ensure};
use semver::Version;

pub(crate) fn update_action_default_version(
    content: &str,
    new_version: &str,
) -> Result<(String, String)> {
    let mut result = String::with_capacity(content.len());
    let mut in_version_input = false;
    let mut old_version = None;

    for line in content.lines() {
        if line.trim() == "version:" && line.starts_with("  ") {
            in_version_input = true;
            result.push_str(line);
            result.push('\n');
            continue;
        }
        if in_version_input {
            let trimmed = line.trim();
            if let Some(value) = trimmed.strip_prefix("default:") {
                let (value, suffix) = value
                    .split_once(" #")
                    .map_or((value, ""), |(value, suffix)| (value, suffix));
                let old = value.trim().trim_matches(['\'', '"']).to_string();
                if old.is_empty() {
                    anyhow::bail!("inputs.version.default in action.yml is empty");
                }
                old_version = Some(old);
                let indent_end = line.len() - line.trim_start().len();
                let indent = line
                    .get(..indent_end)
                    .context("action.yml default indentation is outside the current line")?;
                if suffix.is_empty() {
                    result.push_str(&format!("{indent}default: '{new_version}'\n"));
                } else {
                    result.push_str(&format!("{indent}default: '{new_version}' #{suffix}\n"));
                }
                in_version_input = false;
                continue;
            }
            if line.starts_with("  ") && !line.starts_with("    ") {
                in_version_input = false;
            }
        }
        result.push_str(line);
        result.push('\n');
    }

    let old_version = old_version.context("Missing inputs.version.default in action.yml")?;
    if !content.ends_with('\n') && result.ends_with('\n') {
        result.pop();
    }
    Ok((result, old_version))
}

pub(crate) fn extract_action_default_version(content: &str) -> Option<&str> {
    let mut in_version_input = false;
    for line in content.lines() {
        if line.trim() == "version:" && line.starts_with("  ") {
            in_version_input = true;
            continue;
        }
        if !in_version_input {
            continue;
        }
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("default:") {
            let value = value
                .split_once(" #")
                .map_or(value, |(value, _)| value)
                .trim();
            return Some(value.trim_matches(['\'', '"']));
        }
        if line.starts_with("  ") && !line.starts_with("    ") {
            in_version_input = false;
        }
    }
    None
}

const TAG_DECLARATION: &str = "container_supported_tags=\"";

/// Read the single literal shell assignment used by the container runtime.
/// Reject other assignments instead of validating one value while Bash uses another.
pub(crate) fn extract_action_container_tags(content: &str) -> Result<&str> {
    let mut assignments = content.lines().map(str::trim).filter(|line| {
        !line.starts_with('#')
            && (line.contains("container_supported_tags=")
                || line.contains("container_supported_tags+="))
    });
    let line = assignments
        .next()
        .context("Missing container_supported_tags in action.yml")?;
    ensure!(
        assignments.next().is_none(),
        "Multiple container_supported_tags declarations in action.yml"
    );
    let tags = line
        .strip_prefix(TAG_DECLARATION)
        .and_then(|s| s.strip_suffix('"'))
        .context("Expected one literal container_supported_tags assignment in action.yml")?;
    let mut seen = std::collections::BTreeSet::new();
    for tag in tags.split(' ') {
        let version = Version::parse(tag).with_context(|| {
            format!("container_supported_tags in action.yml has a non-concrete tag: {tag:?}")
        })?;
        ensure!(
            version.build.is_empty() && seen.insert(tag),
            "Duplicate tag or build metadata in action.yml container_supported_tags: {tag:?}"
        );
    }
    Ok(tags)
}

/// Preserve earlier stable releases and stage only the requested prerelease.
pub(crate) fn update_action_container_tags(content: &str, new_version: &str) -> Result<String> {
    let old_tags = extract_action_container_tags(content)?;
    // A validated SemVer without build metadata has a hyphen only for prereleases.
    let mut tags: Vec<_> = old_tags
        .split(' ')
        .filter(|tag| !tag.contains('-') && *tag != new_version)
        .collect();
    tags.push(new_version);
    let mut result = String::with_capacity(content.len() + new_version.len() + 1);
    for line in content.split_inclusive('\n') {
        if line.trim_start().starts_with(TAG_DECLARATION) {
            result.push_str(&line.replacen(old_tags, &tags.join(" "), 1));
        } else {
            result.push_str(line);
        }
    }
    Ok(result)
}
