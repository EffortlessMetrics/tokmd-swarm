mod files;

use self::files::PacketFiles;
use crate::cli::ReviewPacketCheckArgs;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MANIFEST_SCHEMA_JSON: &str =
    include_str!("../../../crates/tokmd/schemas/review-packet-manifest.schema.json");
const EVIDENCE_SCHEMA_JSON: &str =
    include_str!("../../../crates/tokmd/schemas/review-packet-evidence.schema.json");
const REVIEW_MAP_SCHEMA_JSON: &str =
    include_str!("../../../crates/tokmd/schemas/review-map.schema.json");

const REQUIRED_PACKET_ARTIFACTS: &[&str] = &[
    "cockpit.json",
    "evidence.json",
    "review-map.json",
    "review-map.md",
    "comment.md",
];
const HOSTED_COMMENT_COPY: &str = "tokmd-review-packet-comment.md";
const REVIEW_PACKET_CHECK_SCHEMA: &str = "tokmd.review_packet_check.v1";
const VERIFIED_SCHEMAS: &[&str] = &["manifest.json", "evidence.json", "review-map.json"];

pub fn run(args: ReviewPacketCheckArgs) -> Result<()> {
    let report = validate_review_packet_dir(&args.dir)?;
    if let Some(path) = &args.json {
        write_check_receipt(path, &report)?;
    }
    println!(
        "Review packet OK: {} artifact(s) in `{}`",
        report.artifact_count,
        args.dir.display()
    );
    Ok(())
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ReviewPacketCheckReport {
    schema: &'static str,
    ok: bool,
    artifact_count: usize,
    hashes_verified: usize,
    schemas_verified: Vec<&'static str>,
    artifacts: Vec<VerifiedReviewPacketArtifact>,
    errors: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct VerifiedReviewPacketArtifact {
    id: String,
    path: String,
    schema: String,
    media_type: String,
    hash_algo: String,
    hash: String,
}

#[derive(Debug, Deserialize)]
struct ReviewPacketManifest {
    artifacts: Vec<ReviewPacketArtifact>,
}

#[derive(Debug, Deserialize)]
struct ReviewPacketArtifact {
    id: String,
    path: String,
    schema: String,
    media_type: String,
    hash: ReviewPacketArtifactHash,
}

#[derive(Debug, Deserialize)]
struct ReviewPacketArtifactHash {
    algo: String,
    hash: String,
}

fn validate_review_packet_dir(dir: &Path) -> Result<ReviewPacketCheckReport> {
    if !dir.is_dir() {
        bail!("review packet directory does not exist: {}", dir.display());
    }
    let files = PacketFiles::new(dir)?;
    let (manifest_value, manifest_hash) = read_json(&files, "manifest.json")?;
    let (evidence_value, evidence_hash) = read_json(&files, "evidence.json")?;
    let (review_map_value, review_map_hash) = read_json(&files, "review-map.json")?;
    let input_hashes = [
        ("manifest.json", manifest_hash),
        ("evidence.json", evidence_hash),
        ("review-map.json", review_map_hash),
    ];

    let mut errors = Vec::new();
    errors.extend(validate_json_schema(
        &manifest_value,
        MANIFEST_SCHEMA_JSON,
        "manifest.json",
    )?);
    errors.extend(validate_json_schema(
        &evidence_value,
        EVIDENCE_SCHEMA_JSON,
        "evidence.json",
    )?);
    errors.extend(validate_json_schema(
        &review_map_value,
        REVIEW_MAP_SCHEMA_JSON,
        "review-map.json",
    )?);

    let manifest = serde_json::from_value::<ReviewPacketManifest>(manifest_value)
        .context("manifest.json should match review packet manifest shape")?;

    let artifact_count = manifest.artifacts.len();
    errors.extend(validate_manifest_artifacts(
        &files,
        &manifest.artifacts,
        &input_hashes,
    ));

    if !errors.is_empty() {
        bail!("review packet check failed:\n- {}", errors.join("\n- "));
    }

    Ok(ReviewPacketCheckReport {
        schema: REVIEW_PACKET_CHECK_SCHEMA,
        ok: true,
        artifact_count,
        hashes_verified: artifact_count,
        schemas_verified: VERIFIED_SCHEMAS.to_vec(),
        artifacts: verified_artifacts(&manifest.artifacts),
        errors,
    })
}

fn write_check_receipt(path: &Path, report: &ReviewPacketCheckReport) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }

    let json = serde_json::to_string_pretty(report).context("serialize review packet check")?;
    fs::write(path, format!("{json}\n")).with_context(|| format!("write {}", path.display()))
}

// Verify the hash of the exact JSON bytes we decoded, without reopening
// evidence or the review map during manifest validation.
fn read_json(files: &PacketFiles, label: &str) -> Result<(Value, blake3::Hash)> {
    let mut file = files
        .open(Path::new(label))
        .map_err(|err| anyhow::anyhow!("failed to read {label}: {err:#}"))?;
    let mut bytes = Vec::new();
    file.as_file_mut()
        .read_to_end(&mut bytes)
        .with_context(|| format!("failed to read {label}"))?;
    let value =
        serde_json::from_slice(&bytes).with_context(|| format!("failed to parse {label}"))?;
    Ok((value, blake3::hash(&bytes)))
}

fn validate_json_schema(document: &Value, schema_json: &str, label: &str) -> Result<Vec<String>> {
    let schema: Value = serde_json::from_str(schema_json)
        .with_context(|| format!("failed to parse embedded schema for {label}"))?;
    let validator = jsonschema::validator_for(&schema)
        .map_err(|e| anyhow::anyhow!("failed to compile embedded schema for {label}: {e}"))?;

    Ok(validator
        .iter_errors(document)
        .map(|err| {
            format!(
                "{label} schema validation failed: {} at {}",
                err,
                err.instance_path()
            )
        })
        .collect())
}

fn validate_manifest_artifacts(
    files: &PacketFiles,
    artifacts: &[ReviewPacketArtifact],
    input_hashes: &[(&str, blake3::Hash)],
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut seen_paths = BTreeSet::new();

    for artifact in artifacts {
        let relative_path = match packet_relative_path(&artifact.path) {
            Ok(relative_path) => relative_path,
            Err(reason) => {
                errors.push(format!(
                    "artifact `{}` path `{}` is not packet-local: {reason}",
                    artifact.id, artifact.path
                ));
                continue;
            }
        };

        let display_path = portable_path(&relative_path);
        seen_paths.insert(display_path.clone());

        if display_path == HOSTED_COMMENT_COPY {
            errors.push(format!(
                "hosted comment copy `{HOSTED_COMMENT_COPY}` must not be listed in manifest"
            ));
            continue;
        }

        match artifact_hash(files, &relative_path, input_hashes) {
            Ok(hash) => {
                let actual = hash.to_hex();
                if actual.as_str() != artifact.hash.hash {
                    errors.push(format!(
                        "artifact `{}` path `{display_path}` hash mismatch: expected {}, actual {actual}",
                        artifact.id, artifact.hash.hash
                    ));
                }
            }
            Err(err) => errors.push(format!(
                "artifact `{}` path `{display_path}` {err:#}",
                artifact.id
            )),
        }
    }

    for required_path in REQUIRED_PACKET_ARTIFACTS {
        if !seen_paths.contains(*required_path) {
            errors.push(format!(
                "manifest is missing required packet artifact `{required_path}`"
            ));
        }
    }

    errors
}

fn verified_artifacts(artifacts: &[ReviewPacketArtifact]) -> Vec<VerifiedReviewPacketArtifact> {
    artifacts
        .iter()
        .map(|artifact| VerifiedReviewPacketArtifact {
            id: artifact.id.clone(),
            path: artifact.path.clone(),
            schema: artifact.schema.clone(),
            media_type: artifact.media_type.clone(),
            hash_algo: artifact.hash.algo.clone(),
            hash: artifact.hash.hash.clone(),
        })
        .collect()
}

fn artifact_hash(
    files: &PacketFiles,
    relative: &Path,
    input_hashes: &[(&str, blake3::Hash)],
) -> Result<blake3::Hash> {
    if let Some((_, hash)) = input_hashes
        .iter()
        .find(|(name, _)| relative == Path::new(name))
    {
        return Ok(*hash);
    }
    let file = files.open(relative)?;
    let mut hasher = blake3::Hasher::new();
    hasher
        .update_reader(file.as_file())
        .context("could not be read")?;
    Ok(hasher.finalize())
}

fn packet_relative_path(path: &str) -> std::result::Result<PathBuf, &'static str> {
    // Path::components would silently turn "comment.md/." into "comment.md".
    if !path.is_empty() && matches!(path.rsplit(std::path::is_separator).next(), Some("" | ".")) {
        return Err("path must name a file");
    }
    let path = Path::new(path);
    if path.as_os_str().is_empty() {
        return Err("path is empty");
    }

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err("uses parent directory component"),
            Component::RootDir | Component::Prefix(_) => {
                return Err("uses an absolute or rooted path component");
            }
        }
    }

    if normalized.as_os_str().is_empty() {
        return Err("path resolves to the packet directory");
    }

    Ok(normalized)
}

fn portable_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::{
        HOSTED_COMMENT_COPY, REVIEW_PACKET_CHECK_SCHEMA, validate_review_packet_dir,
        write_check_receipt,
    };
    use anyhow::{Context, Result};
    use serde_json::{Value, json};
    use std::fs;
    use std::path::Path;
    use tempfile::tempdir;

    #[test]
    fn valid_packet_passes_with_hosted_comment_copy_outside_manifest() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        fs::write(dir.path().join(HOSTED_COMMENT_COPY), "hosted comment copy")?;

        let report = validate_review_packet_dir(dir.path())?;

        assert_eq!(report.artifact_count, 5);
        assert!(report.ok);
        assert_eq!(report.schema, REVIEW_PACKET_CHECK_SCHEMA);
        assert_eq!(report.hashes_verified, 5);
        assert_eq!(
            report.schemas_verified,
            vec!["manifest.json", "evidence.json", "review-map.json"]
        );
        assert_eq!(report.errors, Vec::<String>::new());
        assert_eq!(
            report
                .artifacts
                .iter()
                .map(|artifact| artifact.path.as_str())
                .collect::<Vec<_>>(),
            vec![
                "cockpit.json",
                "evidence.json",
                "review-map.json",
                "review-map.md",
                "comment.md",
            ]
        );
        Ok(())
    }

    #[test]
    fn can_write_machine_readable_check_receipt() -> Result<()> {
        let sender = tempdir()?;
        write_valid_packet(sender.path())?;
        let dir = tempdir()?;
        for entry in fs::read_dir(sender.path())? {
            let entry = entry?;
            fs::copy(entry.path(), dir.path().join(entry.file_name()))?;
        }
        sender.close()?;

        let report = validate_review_packet_dir(dir.path())?;
        let output = dir.path().join("target").join("review-packet-check.json");
        write_check_receipt(&output, &report)?;

        let receipt = read_json(&output)?;
        assert_eq!(receipt["schema"], REVIEW_PACKET_CHECK_SCHEMA);
        assert_eq!(receipt["ok"], true);
        assert_eq!(receipt["artifact_count"], 5);
        assert_eq!(receipt["hashes_verified"], 5);
        assert_eq!(
            receipt["schemas_verified"],
            json!(["manifest.json", "evidence.json", "review-map.json"])
        );
        assert_eq!(receipt["errors"], json!([]));
        let artifacts = receipt
            .get("artifacts")
            .and_then(Value::as_array)
            .context("missing verified artifacts")?;
        let cockpit = artifacts.first().context("missing cockpit artifact")?;
        assert_eq!(cockpit["path"], "cockpit.json");
        assert_eq!(cockpit["schema"], "tokmd.cockpit_receipt.v3");
        assert_eq!(cockpit["media_type"], "application/json");
        assert_eq!(cockpit["hash_algo"], "blake3");

        let manifest = read_json(&dir.path().join("manifest.json"))?;
        let expected = manifest
            .get("artifacts")
            .and_then(Value::as_array)
            .context("missing manifest artifacts")?;
        assert_eq!(expected.len(), 5);
        assert_eq!(artifacts.len(), expected.len());
        for (actual, listed) in artifacts.iter().zip(expected) {
            let path = listed
                .get("path")
                .and_then(Value::as_str)
                .context("artifact path")?;
            let digest = blake3::hash(&fs::read(dir.path().join(path))?);
            for key in ["id", "path", "schema", "media_type"] {
                let field = listed
                    .get(key)
                    .with_context(|| format!("{path}: missing {key}"))?;
                assert_eq!(actual.get(key), Some(field), "{path}: {key}");
            }
            assert_eq!(actual["hash_algo"], "blake3", "{path}");
            assert_eq!(actual["hash"], digest.to_hex().as_str(), "{path}");
        }
        Ok(())
    }

    #[test]
    fn hash_drift_is_reported() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        fs::write(dir.path().join("comment.md"), "mutated hosted summary")?;

        let err = validate_review_packet_dir(dir.path())
            .err()
            .context("hash drift should fail check")?;
        let msg = err.to_string();

        assert!(msg.contains("hash mismatch"), "{msg}");
        assert!(msg.contains("comment.md"), "{msg}");
        Ok(())
    }

    #[test]
    fn review_map_schema_drift_is_reported() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let path = dir.path().join("review-map.json");
        let mut review_map = read_json(&path)?;
        *review_map.get_mut("schema").context("fixture schema")? = json!("tokmd.review_map.v0");
        write_json(&path, &review_map)?;

        let err = validate_review_packet_dir(dir.path())
            .err()
            .context("schema drift should fail check")?;
        let msg = err.to_string();

        assert!(
            msg.contains("review-map.json schema validation failed"),
            "{msg}"
        );
        Ok(())
    }

    #[test]
    fn manifest_parent_dir_artifact_path_is_rejected() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let path = dir.path().join("manifest.json");
        let mut manifest = read_json(&path)?;
        let cockpit = manifest
            .pointer_mut("/artifacts/0/path")
            .context("fixture cockpit path")?;
        assert_eq!(cockpit, "cockpit.json");
        *cockpit = json!("../cockpit.json");
        write_json(&path, &manifest)?;

        let err = validate_review_packet_dir(dir.path())
            .err()
            .context("parent-dir artifact path should fail check")?;
        let msg = err.to_string();

        assert!(msg.contains("parent directory component"), "{msg}");
        assert!(msg.contains("cockpit"), "{msg}");
        Ok(())
    }

    #[test]
    fn manifest_paths_must_end_with_a_file_name() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let manifest_path = dir.path().join("manifest.json");
        let original = read_json(&manifest_path)?;
        for spelling in ["comment.md/", "comment.md/.", "./comment.md"] {
            let mut manifest = original.clone();
            let path = manifest
                .get_mut("artifacts")
                .and_then(Value::as_array_mut)
                .and_then(|entries| {
                    entries
                        .iter_mut()
                        .find(|a| a.get("path").and_then(Value::as_str) == Some("comment.md"))
                })
                .and_then(|comment| comment.get_mut("path"))
                .ok_or_else(|| anyhow::anyhow!("missing fixture comment"))?;
            *path = json!(spelling);
            write_json(&manifest_path, &manifest)?;
            let result = validate_review_packet_dir(dir.path());
            if spelling == "./comment.md" {
                anyhow::ensure!(result?.hashes_verified == 5);
            } else {
                let error = result
                    .err()
                    .ok_or_else(|| anyhow::anyhow!("certified directory spelling {spelling}"))?;
                anyhow::ensure!(error.to_string().contains("must name a file"), "{error}");
            }
        }
        Ok(())
    }

    #[test]
    fn hosted_comment_copy_must_not_be_listed_in_manifest() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        fs::write(dir.path().join(HOSTED_COMMENT_COPY), "hosted comment copy")?;

        let hosted_artifact = artifact(
            "hosted-comment",
            HOSTED_COMMENT_COPY,
            "markdown",
            "text/markdown",
            "hosted comment copy",
        );
        append_artifact(dir.path(), hosted_artifact)?;

        let err = validate_review_packet_dir(dir.path())
            .err()
            .context("hosted comment copy in manifest should fail check")?;
        let msg = err.to_string();

        assert!(msg.contains("must not be listed in manifest"), "{msg}");
        Ok(())
    }

    #[test]
    fn review_packet_distinguishes_a_hosted_hard_link_from_a_separate_copy() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let comment = dir.path().join("comment.md");
        let hosted = dir.path().join(HOSTED_COMMENT_COPY);
        fs::copy(&comment, &hosted)?;
        anyhow::ensure!(validate_review_packet_dir(dir.path())?.ok);
        fs::remove_file(&hosted)?;
        fs::hard_link(&comment, &hosted)?;
        let error = validate_review_packet_dir(dir.path())
            .err()
            .ok_or_else(|| anyhow::anyhow!("accepted a hard link to the hosted copy"))?;
        anyhow::ensure!(
            error.to_string().contains("must not be listed in manifest"),
            "{error:#}"
        );
        Ok(())
    }

    #[test]
    fn json_schema_and_hash_use_one_read() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let files = super::PacketFiles::new(dir.path())?;
        let name = "evidence.json";
        let path = dir.path().join(name);
        let expected = blake3::hash(&fs::read(&path)?);
        let (value, digest) = super::read_json(&files, name)?;
        anyhow::ensure!(value.is_object());
        fs::write(&path, b"{}")?;
        let hash = super::artifact_hash(&files, Path::new(name), &[(name, digest)])?;
        anyhow::ensure!(hash == expected);
        anyhow::ensure!(super::artifact_hash(&files, Path::new(name), &[])? != expected);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn open_artifact_keeps_the_verified_file_across_a_rename() -> Result<()> {
        let dir = tempdir()?;
        let name = Path::new("comment.md");
        let path = dir.path().join(name);
        fs::write(&path, b"first")?;
        let packet = super::PacketFiles::new(dir.path())?;
        let file = packet.open(name)?;
        fs::rename(&path, dir.path().join("saved.md"))?;
        fs::write(path, b"second")?;
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(file.as_file())?;
        anyhow::ensure!(hasher.finalize() == blake3::hash(b"first"));
        anyhow::ensure!(super::artifact_hash(&packet, name, &[])? == blake3::hash(b"second"));
        Ok(())
    }

    #[test]
    fn nested_proof_artifact_is_hash_verified() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        fs::create_dir_all(dir.path().join("proof"))?;
        let proof_json = r#"{"schema":"tokmd.proof_run_observation.v1","entries":[]}"#;
        let path = "proof/proof-run-observation.json";
        fs::write(dir.path().join(path), proof_json)?;
        append_proof_artifact(dir.path(), path, proof_json)?;

        let report = validate_review_packet_dir(dir.path())?;

        assert_eq!(report.artifact_count, 6);
        let proof_artifact = report
            .artifacts
            .iter()
            .find(|artifact| artifact.path == path)
            .context("proof artifact should be verified")?;
        assert_eq!(proof_artifact.schema, "tokmd.proof_run_observation.v1");
        assert_eq!(proof_artifact.media_type, "application/json");
        assert_eq!(
            proof_artifact.hash,
            blake3::hash(proof_json.as_bytes()).to_hex().as_str()
        );

        fs::write(dir.path().join(path), b"{}")?;
        let err = validate_review_packet_dir(dir.path())
            .err()
            .context("accepted a changed proof artifact")?;
        let message = err.to_string();
        anyhow::ensure!(
            message.contains(path) && message.contains("hash mismatch"),
            "{message}"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn review_packet_rejects_a_directory_alias_of_the_hosted_copy() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        let content = "hosted comment copy";
        fs::write(dir.path().join(HOSTED_COMMENT_COPY), content)?;
        std::os::unix::fs::symlink(".", dir.path().join("alias"))?;
        append_artifact(
            dir.path(),
            artifact(
                "hosted-comment",
                &format!("alias/{HOSTED_COMMENT_COPY}"),
                "markdown",
                "text/markdown",
                content,
            ),
        )?;

        let error = validate_review_packet_dir(dir.path())
            .err()
            .ok_or_else(|| anyhow::anyhow!("accepted the reserved hosted comment copy"))?;
        let message = error.to_string();
        anyhow::ensure!(
            message.contains("must not be listed in manifest"),
            "{message}"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn packet_json_inputs_must_be_regular_files_before_decoding() -> Result<()> {
        for name in ["manifest.json", "evidence.json", "review-map.json"] {
            let dir = tempdir()?;
            write_valid_packet(dir.path())?;
            let path = dir.path().join(name);
            fs::rename(&path, dir.path().join("original.json"))?;
            std::os::unix::fs::symlink("original.json", &path)?;
            let error = validate_review_packet_dir(dir.path())
                .err()
                .ok_or_else(|| anyhow::anyhow!("accepted a link as {name}"))?;
            let message = format!("{error:#}");
            anyhow::ensure!(
                message.starts_with(&format!("failed to read {name}: is not a regular file")),
                "{message}"
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn review_packet_rejects_proof_directory_symlink_escape() -> Result<()> {
        let dir = tempdir()?;
        let external = tempdir()?;
        write_valid_packet(dir.path())?;
        let proof_json = r#"{"schema":"tokmd.proof_run_observation.v1","entries":[]}"#;
        fs::write(external.path().join("observation.json"), proof_json)?;
        std::os::unix::fs::symlink(external.path(), dir.path().join("proof"))?;
        append_proof_artifact(dir.path(), "proof/observation.json", proof_json)?;

        let error = validate_review_packet_dir(dir.path())
            .err()
            .ok_or_else(|| anyhow::anyhow!("external proof artifact was certified packet-local"))?;
        let message = error.to_string();
        anyhow::ensure!(message.contains("proof/observation.json"), "{message}");
        anyhow::ensure!(message.contains("outside packet directory"), "{message}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn review_packet_accepts_internal_proof_directory_symlink() -> Result<()> {
        let dir = tempdir()?;
        write_valid_packet(dir.path())?;
        fs::create_dir(dir.path().join("stored-proof"))?;
        let proof_json = r#"{"schema":"tokmd.proof_run_observation.v1","entries":[]}"#;
        fs::write(dir.path().join("stored-proof/observation.json"), proof_json)?;
        std::os::unix::fs::symlink("stored-proof", dir.path().join("proof"))?;
        append_proof_artifact(dir.path(), "proof/observation.json", proof_json)?;

        let report = validate_review_packet_dir(dir.path())?;
        anyhow::ensure!(report.ok && report.hashes_verified == 6);
        anyhow::ensure!(report.artifacts.iter().any(|artifact| {
            artifact.path == "proof/observation.json"
                && artifact.hash == blake3::hash(proof_json.as_bytes()).to_hex().as_str()
        }));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn review_packet_accepts_symlinked_packet_root() -> Result<()> {
        let dir = tempdir()?;
        let parent = tempdir()?;
        write_valid_packet(dir.path())?;
        let alias = parent.path().join("packet");
        std::os::unix::fs::symlink(dir.path(), &alias)?;

        let report = validate_review_packet_dir(&alias)?;
        anyhow::ensure!(report.ok && report.hashes_verified == 5);
        Ok(())
    }

    fn append_proof_artifact(dir: &Path, path: &str, content: &str) -> Result<()> {
        append_artifact(
            dir,
            artifact(
                "proof-run-observation",
                path,
                "tokmd.proof_run_observation.v1",
                "application/json",
                content,
            ),
        )
    }

    fn append_artifact(dir: &Path, entry: Value) -> Result<()> {
        let manifest_path = dir.join("manifest.json");
        let mut manifest = read_json(&manifest_path)?;
        let artifacts = manifest
            .get_mut("artifacts")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| anyhow::anyhow!("fixture manifest has no artifacts array"))?;
        artifacts.push(entry);
        write_json(&manifest_path, &manifest)
    }

    fn write_valid_packet(dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;

        let cockpit_json = r#"{"schema_version":3,"mode":"cockpit"}"#;
        let evidence_json = serde_json::to_string_pretty(&json!({
            "schema": "tokmd.review_packet_evidence.v1",
            "overall_status": "pass",
            "base_ref": "main",
            "head_ref": "feature",
            "gates": [],
        }))?;
        let review_map_json = serde_json::to_string_pretty(&json!({
            "schema": "tokmd.review_map.v1",
            "base_ref": "main",
            "head_ref": "feature",
            "source": "cockpit.review_plan",
            "item_count": 0,
            "items": [],
        }))?;
        let review_map_md = "# Review Map\n\nNo prioritized files were identified.\n";
        let comment_md = "## tokmd cockpit\n\nReview packet artifacts.\n";

        fs::write(dir.join("cockpit.json"), cockpit_json)?;
        fs::write(dir.join("evidence.json"), &evidence_json)?;
        fs::write(dir.join("review-map.json"), &review_map_json)?;
        fs::write(dir.join("review-map.md"), review_map_md)?;
        fs::write(dir.join("comment.md"), comment_md)?;

        let manifest = json!({
            "schema": "tokmd.review_packet_manifest.v1",
            "generated_by": {
                "name": "tokmd",
                "version": "1.10.0",
                "mode": "cockpit",
                "arguments": ["cockpit", "--review-packet-dir"],
            },
            "generated_at_ms": 0,
            "base_ref": "main",
            "head_ref": "feature",
            "verdict": {
                "status": "pass",
                "blocking": false,
                "reason": "cockpit review packets are advisory by default",
                "evidence": evidence_summary(),
            },
            "capabilities": {
                "evidence": evidence_capabilities(),
            },
            "artifacts": [
                artifact(
                    "cockpit",
                    "cockpit.json",
                    "tokmd.cockpit_receipt.v3",
                    "application/json",
                    cockpit_json,
                ),
                artifact(
                    "evidence",
                    "evidence.json",
                    "tokmd.review_packet_evidence.v1",
                    "application/json",
                    &evidence_json,
                ),
                artifact(
                    "review-map",
                    "review-map.json",
                    "tokmd.review_map.v1",
                    "application/json",
                    &review_map_json,
                ),
                artifact(
                    "review-map-md",
                    "review-map.md",
                    "markdown",
                    "text/markdown",
                    review_map_md,
                ),
                artifact(
                    "comment",
                    "comment.md",
                    "markdown",
                    "text/markdown",
                    comment_md,
                ),
            ],
        });
        write_json(&dir.join("manifest.json"), &manifest)
    }

    fn evidence_summary() -> Value {
        json!({
            "details": "evidence.json#/gates",
            "total_gates": 0,
            "available": 0,
            "degraded": 0,
            "stale": 0,
            "skipped": 0,
            "unavailable": 0,
            "missing": 0,
        })
    }

    fn evidence_capabilities() -> Value {
        json!({
            "details": "evidence.json#/gates",
            "available": [],
            "degraded": [],
            "stale": [],
            "skipped": [],
            "unavailable": [],
            "missing": [],
        })
    }

    fn artifact(id: &str, path: &str, schema: &str, media_type: &str, content: &str) -> Value {
        json!({
            "id": id,
            "path": path,
            "schema": schema,
            "media_type": media_type,
            "hash": {
                "algo": "blake3",
                "hash": blake3::hash(content.as_bytes()).to_hex().to_string(),
            },
        })
    }

    fn read_json(path: &Path) -> Result<Value> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
    }

    fn write_json(path: &Path, value: &Value) -> Result<()> {
        fs::write(path, serde_json::to_vec_pretty(value)?)
            .with_context(|| format!("write {}", path.display()))
    }
}
