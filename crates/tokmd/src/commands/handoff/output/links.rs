//! External evidence links and the optional receipts produced for them.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{Value, json};
use tokmd_types::ArtifactEntry;

use super::write_text_artifact;

struct LinkReceipt {
    name: &'static str,
    file: &'static str,
    schema: &'static str,
    description: &'static str,
    render: fn(&HandoffLinkInputs<'_>) -> Value,
}

const REVIEW: LinkReceipt = LinkReceipt {
    name: "review-links",
    render: |links| review_links_json(links.review_packet_dir, links.review_packet_check),
    file: "review-links.json",
    schema: "tokmd.handoff_review_links.v1",
    description: "Linked cockpit review packet artifacts",
};
const PROOF: LinkReceipt = LinkReceipt {
    name: "proof-links",
    render: |links| proof_links_json(links.affected, links.proof_plan, links.proof_route),
    file: "proof-links.json",
    schema: "tokmd.handoff_proof_links.v1",
    description: "Linked proof-route, affected-proof, and proof-plan artifacts",
};
const EVIDENCE: LinkReceipt = LinkReceipt {
    name: "evidence-packet-links",
    render: |links| evidence_packet_links_json(links.evidence_packet),
    file: "evidence-packet-links.json",
    schema: "tokmd.handoff_evidence_packet_links.v1",
    description: "Linked tokmd evidence packet manifest",
};

pub(in crate::commands::handoff) struct HandoffLinkInputs<'a> {
    pub(in crate::commands::handoff) review_packet_dir: Option<&'a Path>,
    pub(in crate::commands::handoff) review_packet_check: Option<&'a Path>,
    pub(in crate::commands::handoff) affected: Option<&'a Path>,
    pub(in crate::commands::handoff) proof_plan: Option<&'a Path>,
    pub(in crate::commands::handoff) proof_route: Option<&'a Path>,
    pub(in crate::commands::handoff) evidence_packet: Option<&'a Path>,
}

const REVIEW_FILES: [(&str, &str); 6] = [
    ("comment", "comment.md"),
    ("review_map_md", "review-map.md"),
    ("review_map_json", "review-map.json"),
    ("evidence", "evidence.json"),
    ("manifest", "manifest.json"),
    ("cockpit", "cockpit.json"),
];

impl HandoffLinkInputs<'_> {
    // Keep every input referenced by the link receipts out of the write set.
    pub(in crate::commands::handoff) fn linked_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        [
            self.review_packet_check,
            self.affected,
            self.proof_plan,
            self.proof_route,
            self.evidence_packet,
        ]
        .into_iter()
        .flatten()
        .map(Path::to_owned)
        .chain(
            self.review_packet_dir
                .into_iter()
                .flat_map(|dir| REVIEW_FILES.map(|(_, name)| dir.join(name))),
        )
    }

    fn receipts(&self) -> [(&'static LinkReceipt, bool); 3] {
        [
            (
                &REVIEW,
                self.review_packet_dir.is_some() || self.review_packet_check.is_some(),
            ),
            (&PROOF, proof_links_present(self)),
            (&EVIDENCE, self.evidence_packet.is_some()),
        ]
    }

    pub(in crate::commands::handoff) fn output_names(&self) -> Vec<&'static str> {
        let mut names = vec![
            "manifest.json",
            "map.jsonl",
            "intelligence.json",
            "code.txt",
            "work-order.md",
        ];
        names.extend(
            self.receipts()
                .into_iter()
                .filter_map(|(receipt, active)| active.then_some(receipt.file)),
        );
        names
    }

    // This iterator is consumed only when the output directory also contains
    // scan inputs. Old link receipts are exclusions, never new write targets.
    pub(in crate::commands::handoff) fn previous_receipts<'a>(
        &self,
        dir: &'a Path,
        inputs: &'a [PathBuf],
    ) -> impl Iterator<Item = PathBuf> + 'a {
        self.receipts()
            .into_iter()
            .filter_map(move |(receipt, active)| {
                if active {
                    return None;
                }
                let path = dir.join(receipt.file);
                if !receipt.recognizes(&path) {
                    return None;
                }
                let resolved = path.canonicalize().ok()?;
                if inputs
                    .iter()
                    .any(|source| source.canonicalize().is_ok_and(|input| input == resolved))
                {
                    return None;
                }
                Some(path)
            })
    }
}

impl LinkReceipt {
    fn recognizes(&self, path: &Path) -> bool {
        // The name alone does not establish ownership. Never read a special
        // file, follow a symlink or parse an unbounded user file here.
        const MAX_BYTES: u64 = 1024 * 1024;
        if !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_BYTES) {
            return false;
        }
        let Ok(file) = File::open(path) else {
            return false;
        };
        let mut bytes = Vec::new();
        if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_BYTES
        {
            return false;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            return false;
        };
        value.get("schema").and_then(Value::as_str) == Some(self.schema)
            && value.pointer("/semantics/kind").and_then(Value::as_str) == Some("external_links")
            && value.pointer("/semantics/copied").and_then(Value::as_bool) == Some(false)
    }
}

pub(in crate::commands::handoff) fn write_link_artifacts(
    out_dir: &Path,
    links: &HandoffLinkInputs<'_>,
) -> Result<Vec<ArtifactEntry>> {
    let mut artifacts = Vec::new();
    for (receipt, active) in links.receipts() {
        if active {
            let json = serde_json::to_string_pretty(&(receipt.render)(links))?;
            artifacts.push(write_text_artifact(
                out_dir,
                receipt.name,
                receipt.file,
                receipt.description,
                &json,
            )?);
        }
    }
    Ok(artifacts)
}

fn review_links_json(
    review_packet_dir: Option<&Path>,
    review_packet_check: Option<&Path>,
) -> Value {
    let packet_artifacts = review_packet_dir
        .map(|dir| {
            REVIEW_FILES
                .into_iter()
                .map(|(name, relative)| path_link(name, &dir.join(relative)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    json!({
        "schema": REVIEW.schema,
        "review_packet_dir": review_packet_dir.map(path_string),
        "review_packet_check": review_packet_check.map(|path| path_link("review_packet_check", path)),
        "artifacts": packet_artifacts,
        "semantics": {
            "kind": "external_links",
            "copied": false,
            "integrity_source": "cargo xtask review-packet-check"
        }
    })
}

fn proof_links_json(
    affected: Option<&Path>,
    proof_plan: Option<&Path>,
    proof_route: Option<&Path>,
) -> Value {
    let mut artifacts = Vec::new();
    if let Some(path) = proof_route {
        artifacts.push(path_link("proof_route", path));
    }
    if let Some(path) = affected {
        artifacts.push(path_link("affected", path));
    }
    if let Some(path) = proof_plan {
        artifacts.push(path_link("proof_plan", path));
    }

    json!({
        "schema": PROOF.schema,
        "artifacts": artifacts,
        "semantics": {
            "kind": "external_links",
            "copied": false,
            "integrity_source": "linked proof artifacts"
        }
    })
}

fn evidence_packet_links_json(evidence_packet: Option<&Path>) -> Value {
    json!({
        "schema": EVIDENCE.schema,
        "evidence_packet": evidence_packet.map(|path| path_link("evidence_packet", path)),
        "semantics": {
            "kind": "external_links",
            "copied": false,
            "integrity_source": "tokmd evidence-packet manifest"
        }
    })
}

pub(super) fn proof_links_present(links: &HandoffLinkInputs<'_>) -> bool {
    links.affected.is_some() || links.proof_plan.is_some() || links.proof_route.is_some()
}

fn path_link(name: &str, path: &Path) -> Value {
    let metadata = path.metadata().ok();
    let bytes = metadata
        .as_ref()
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len());

    json!({
        "name": name,
        "path": path_string(path),
        "exists": metadata.is_some(),
        "bytes": bytes,
    })
}

pub(super) fn path_string(path: &Path) -> String {
    // Preflight has verified that the native path has a UTF-8 spelling.
    let name = path.display().to_string();
    if cfg!(windows) {
        name.replace('\\', "/")
    } else {
        name
    }
}
