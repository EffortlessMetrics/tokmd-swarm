//! Check the existing publisher, installed consumer, finalization and promotion receipts.

use super::hosted::{Bundle, array, field, time};
use super::manifest::{Locator, Manifest, Release, digest, hex};
use super::{IMAGE, PUBLIC};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const SMOKE: &str = "tokmd.release_consumer_smoke.v2";
const BINS: [&str; 5] = [
    "linux-amd64",
    "linux-arm64",
    "macos-amd64",
    "macos-arm64",
    "windows-amd64",
];

pub(super) fn candidate(m: &Manifest, b: &Bundle) -> Result<String> {
    let candidate = b.get(&format!("container-candidate-{}.json", m.source_sha))?;
    let hash = field(candidate, "digest")
        .as_str()
        .filter(|s| digest(s))
        .context("missing candidate digest")?;
    ensure!(
        *candidate
            == json!({
                "schema":"tokmd.release-candidate/v1","source_commit":m.source_sha,"version":m.workspace_version,
                "candidate_ref":format!("{IMAGE}:candidate-{}",m.source_sha),"digest":hash,
                "platforms":["linux/amd64","linux/arm64"],"anonymous_pull":true,"version_smoke":true,
                "mounted_packet":{"schema":"tokmd.evidence-packet/v1","status":"complete","content":true}
            }),
        "incomplete candidate receipt"
    );
    Ok(hash.to_owned())
}

pub(super) fn identity(m: &Manifest, r: &Release, names: &[String]) -> Value {
    json!({"source_commit":m.source_sha,"source_tree":m.source_tree,"tag":m.tag,
        "version":m.workspace_version,"repository":PUBLIC,"run_id":r.run_id.to_string(),
        "run_attempt":r.run_attempt.to_string(),"members":names})
}

pub(super) fn publisher<'a>(
    m: &Manifest,
    r: &Release,
    b: &'a Bundle,
    names: &[String],
) -> Result<&'a Value> {
    ensure!(
        !names.is_empty()
            && names.iter().any(|n| n == "tokmd")
            && b.get("workflow-identity.json")? == &identity(m, r, names),
        "publisher identity mismatch"
    );
    let inventory = b.get("registry-inventory.json")?;
    let observed = time(field(inventory, "generated_at"))?;
    ensure!(
        observed >= b.started
            && observed < b.uploaded + time::Duration::SECOND
            && field(inventory, "schema_version")
                == crate::tasks::publish::PUBLISH_REGISTRY_SCHEMA_VERSION
            && field(inventory, "workspace_version") == &m.workspace_version
            && field(inventory, "status") == "passed"
            && field(inventory, "dependency_check_scope") == "workspace_internal_publish_edges",
        "unverified registry observation"
    );
    let mut expected = names.iter().map(String::as_str).collect::<BTreeSet<_>>();
    ensure!(expected.len() == names.len(), "duplicate plan member");
    let receipt = b.get("publish-receipt.json")?;
    let order = array(receipt, "publish_order")?;
    let inventory_rows = array(inventory, "crates")?;
    ensure!(
        order.len() == names.len() && inventory_rows.len() == order.len(),
        "incomplete registry order"
    );
    for (c, ordered) in inventory_rows.iter().zip(order) {
        ensure!(
            field(c, "name") == ordered
                && expected.remove(field(c, "name").as_str().context("missing crate")?)
                && field(c, "version") == &m.workspace_version
                && field(c, "state") == "present"
                && field(c, "dependencies_resolvable") == true
                && c.get("error") == Some(&Value::Null),
            "unobserved crate"
        );
    }
    ensure!(expected.is_empty(), "incomplete registry coverage");
    for c in array(receipt, "crates")? {
        let update = time(field(c, "updated_at"))?;
        ensure!(
            b.started <= update && update <= observed,
            "stale publication entry"
        );
    }
    Ok(receipt)
}

fn binary(platform: &str) -> String {
    format!(
        "tokmd-{platform}{}",
        if platform == "windows-amd64" {
            ".exe"
        } else {
            ""
        }
    )
}

pub(super) struct Assets {
    pub(super) id: u64,
    pub(super) digests: BTreeMap<String, String>,
    pub(super) body: String,
}

// GitHub may use CRLF or strip the last newline. Preserve all other
// whitespace, including indentation that changes Markdown rendering.
fn body(v: &Value) -> String {
    let mut text = field(v, "body")
        .as_str()
        .unwrap_or_default()
        .replace("\r\n", "\n");
    text.truncate(text.trim_end_matches('\n').len());
    text
}

pub(super) fn check_body(v: &Value, expected: &str) -> Result<()> {
    let served = body(v);
    let prefix = expected.trim_end_matches('\n');
    ensure!(
        !prefix.is_empty()
            && served
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.is_empty() || tail.starts_with("\n\n")),
        "GitHub Release does not start with the verified body"
    );
    Ok(())
}

pub(super) fn release(v: &Value, m: &Manifest) -> Result<u64> {
    ensure!(
        field(v, "tag_name") == &m.tag
            && field(v, "draft") == false
            && field(v, "prerelease") == false,
        "wrong Release"
    );
    field(v, "id")
        .as_u64()
        .filter(|id| *id > 0)
        .context("missing Release id")
}

pub(super) fn assets(v: &Value, m: &Manifest) -> Result<Assets> {
    let id = release(v, m)?;
    let mut required = BINS.map(binary).into_iter().collect::<BTreeSet<_>>();
    required.extend([
        "checksums.txt".into(),
        "completions.tar.gz".into(),
        "tokmd-wasm-bundle-size.txt".into(),
        format!("tokmd-wasm-{}.tar.gz", m.tag),
        format!("tokmd-wasm-{}.sha256", m.tag),
    ]);
    let mut digests = BTreeMap::new();
    for item in array(v, "assets")? {
        let name = field(item, "name").as_str().context("missing asset name")?;
        let hash = field(item, "digest")
            .as_str()
            .filter(|h| digest(h))
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("missing asset digest")?;
        ensure!(
            required.remove(name)
                && field(item, "state") == "uploaded"
                && field(item, "size").as_u64().is_some_and(|n| n > 0),
            "unexpected or incomplete release asset"
        );
        digests.insert(name.to_owned(), hash.to_owned());
    }
    ensure!(required.is_empty(), "incomplete release asset set");
    Ok(Assets {
        id,
        digests,
        body: body(v),
    })
}

fn subject(v: &Value, m: &Manifest, r: &Release) -> bool {
    field(v, "schema") == SMOKE
        && field(v, "source_commit") == &m.source_sha
        && field(v, "repository") == PUBLIC
        && field(v, "tag") == &m.tag
        && field(v, "expected_version") == &m.workspace_version
        && field(v, "release_kind") == "stable"
        && field(v, "run_id") == &r.run_id.to_string()
        && field(v, "run_attempt") == &r.run_attempt.to_string()
}

fn checked_sha(v: &Value, index: &Assets, name: &str) -> bool {
    index
        .digests
        .get(name)
        .is_some_and(|hash| field(v, "sha256") == hash)
}

pub(super) fn consumers(
    m: &Manifest,
    r: &Release,
    b: &Bundle,
    index: &Assets,
    hash: &str,
) -> Result<()> {
    let v = b.get(&format!("{SMOKE}.json"))?;
    ensure!(
        subject(v, m, r) && field(v, "overall") == "passed" && v.get("reason").is_none(),
        "invalid consumer verdict"
    );
    let mut expected = BINS
        .map(|p| format!("binary-{p}"))
        .into_iter()
        .collect::<BTreeSet<_>>();
    expected.extend(
        [
            "release-assets",
            "nix",
            "wasm",
            "action-binary",
            "action-container",
        ]
        .map(str::to_owned),
    );
    for row in array(v, "entries")? {
        let kind = field(row, "kind")
            .as_str()
            .context("missing consumer kind")?;
        ensure!(
            subject(row, m, r) && field(row, "status") == "passed",
            "unverified consumer"
        );
        if kind == "binary" {
            let key = field(row, "surface").as_str().context("missing platform")?;
            let platform = key
                .strip_prefix("binary-")
                .context("invalid binary platform")?;
            let file = binary(platform);
            ensure!(
                expected.remove(key)
                    && field(row, "artifact") == &file
                    && checked_sha(row, index, &file)
                    && field(row, "observed_version") == &format!("tokmd {}", m.workspace_version),
                "binary mismatch"
            );
            continue;
        }
        ensure!(
            !kind.starts_with("binary-")
                && expected.remove(kind)
                && row.get("surface").is_none()
                && row.get("artifact").is_none(),
            "noncanonical consumer"
        );
        let ok = match kind {
            "release-assets" => {
                field(row, "checksums") == "passed"
                    && field(row, "attestations") == "passed"
                    && field(row, "assets") == &json!(index.digests)
            }
            "wasm" => checked_sha(row, index, &format!("tokmd-wasm-{}.tar.gz", m.tag)),
            "nix" => field(row, "observed_version") == &format!("tokmd {}", m.workspace_version),
            "action-binary" | "action-container" => {
                field(row, "observed_version") == &m.workspace_version
                    && matches!(
                        field(row, "packet_status").as_str(),
                        Some("complete" | "partial")
                    )
                    && if kind == "action-binary" {
                        checked_sha(row, index, "tokmd-linux-amd64")
                    } else {
                        field(row, "digest") == hash
                    }
            }
            _ => false,
        };
        ensure!(ok, "consumer content mismatch");
    }
    ensure!(expected.is_empty(), "missing consumer rows");
    Ok(())
}

pub(super) struct Inputs<'a> {
    pub(super) names: &'a [String],
    pub(super) publisher: &'a Bundle,
    pub(super) consumer: &'a Bundle,
    pub(super) index: &'a Assets,
    pub(super) hash: &'a str,
}

pub(super) fn finalization(m: &Manifest, r: &Release, b: &Bundle, x: &Inputs<'_>) -> Result<()> {
    let mut expected = identity(m, r, x.names);
    let obj = expected
        .as_object_mut()
        .context("missing stable identity")?;
    obj.insert("schema".into(), json!("tokmd.release_finalization.v1"));
    obj.insert("status".into(), json!("passed"));
    obj.insert("publisher".into(), x.publisher.reference.clone());
    obj.insert("consumer".into(), x.consumer.reference.clone());
    obj.insert("assets".into(), json!(x.index.digests));
    obj.insert("release_id".into(), json!(x.index.id));
    obj.insert("container_digest".into(), json!(x.hash));
    for key in [
        "release_created",
        "assets_complete",
        "registry_complete",
        "consumer_verified",
        "latest",
    ] {
        obj.insert(key.into(), Value::Bool(true));
    }
    ensure!(
        x.publisher.uploaded <= b.uploaded
            && x.consumer.uploaded <= b.uploaded
            && b.get("tokmd.release_finalization.v1.json")? == &expected,
        "inconsistent finalization"
    );
    Ok(())
}

pub(super) fn aliases(m: &Manifest) -> Result<[String; 3]> {
    let v = semver::Version::parse(&m.workspace_version)?;
    Ok([
        v.major.to_string(),
        format!("{}.{}", v.major, v.minor),
        "latest".into(),
    ])
}

pub(super) fn promotion(
    m: &Manifest,
    r: &Release,
    a: &Locator,
    b: &Bundle,
    finalized: &Bundle,
    x: &Inputs<'_>,
) -> Result<()> {
    let v = b.get("release-alias-promotion.json")?;
    let observed = time(field(v, "inventory_observed_at"))?;
    // Python's timezone.utc.isoformat() writes +00:00, unlike the inventory.
    let saved = field(v, "observed_at")
        .as_str()
        .context("missing promotion time")?;
    ensure!(
        saved.ends_with("+00:00") || saved.ends_with('Z'),
        "missing UTC promotion time"
    );
    let saved = time::OffsetDateTime::parse(saved, &time::format_description::well_known::Rfc3339)?;
    ensure!(
        finalized.finished < b.triggered
            && b.started <= observed
            && observed <= saved
            && saved < b.uploaded + time::Duration::SECOND
            && v.get("reason").is_none()
            && field(v, "schema") == "tokmd.release_alias_promotion.v2"
            && field(v, "overall") == "passed"
            && field(v, "stage") == "complete"
            && field(v, "recovery") == "none"
            && field(v, "repository") == PUBLIC
            && field(v, "image") == IMAGE
            && field(v, "tag") == &m.tag
            && field(v, "source_commit") == &m.source_sha
            && field(v, "source_tree") == &m.source_tree
            && field(v, "run_id") == &r.run_id.to_string()
            && field(v, "run_attempt") == &r.run_attempt.to_string()
            && field(v, "promotion_run") == &a.run_id.to_string()
            && field(v, "promotion_attempt") == &a.run_attempt.to_string()
            && field(v, "workflow_source") == &m.source_sha
            && field(v, "release_id") == x.index.id
            && field(v, "finalization") == &finalized.reference
            && field(v, "expected_digest") == x.hash,
        "promotion identity mismatch"
    );
    let before = field(v, "before")
        .as_object()
        .context("missing alias preconditions")?;
    let target = json!({"digest":x.hash,"version":m.workspace_version});
    let mut wanted = BTreeMap::new();
    let mut changes = Vec::new();
    let version = semver::Version::parse(&m.workspace_version)?;
    let create = field(v, "create_minor")
        .as_bool()
        .context("missing alias policy")?;
    ensure!(
        before.len() == 3 && (!create || version.patch == 0),
        "invalid alias policy"
    );
    for (i, name) in aliases(m)?.into_iter().enumerate() {
        let old = before.get(&name).context("missing alias precondition")?;
        if old != &target {
            if old.is_null() {
                ensure!(i == 1 && create, "unexpected missing alias");
            } else {
                let previous = semver::Version::parse(
                    field(old, "version")
                        .as_str()
                        .context("missing prior version")?,
                )?;
                ensure!(
                    field(old, "digest").as_str().is_some_and(digest)
                        && previous < version
                        && previous.major == version.major
                        && previous.pre.is_empty()
                        && previous.build.is_empty()
                        && (i != 1 || (!create && previous.minor == version.minor)),
                    "invalid alias progression"
                );
            }
            changes.push(name.clone());
        }
        wanted.insert(name, target.clone());
    }
    let previous = field(v, "v1_before")
        .as_str()
        .filter(|s| hex(s, 40))
        .context("missing Action alias precondition")?;
    if previous != m.source_sha {
        changes.push("v1".into());
    }
    wanted.insert("v1".into(), json!(m.source_sha));
    ensure!(
        field(v, "attempted") == &json!(changes) && field(v, "verified") == &json!(wanted),
        "alias readback mismatch"
    );
    Ok(())
}
