//! Supply-chain evidence gate for cockpit receipts.

use std::path::Path;
use std::process::Command;

use anyhow::Result;
use serde::Deserialize;
use tokmd_types::cockpit::{
    CommitMatch, EvidenceSource, GateMeta, GateStatus, ScopeCoverage, SupplyChainGate,
    Vulnerability,
};

use crate::change_surface::GitChanges;

/// Compute supply-chain gate evidence.
///
/// The gate is scoped to `Cargo.lock` changes. It runs `cargo audit --json`
/// when the tool is available; otherwise it records pending local evidence.
#[cfg(feature = "git")]
pub(crate) fn compute_supply_chain_gate(
    repo_root: &Path,
    changes: &GitChanges,
) -> Result<Option<SupplyChainGate>> {
    // An audit from the repository root can only speak for the root
    // lockfile. Keep moved-away and nested locks visible as untested.
    let is_lock = |path: &str| path == "Cargo.lock" || path.ends_with("/Cargo.lock");
    let mut relevant = Vec::new();
    for (old, path) in changes.pairs() {
        if is_lock(path) || old.is_some_and(is_lock) {
            relevant.extend(old.into_iter().chain([path]).map(str::to_owned));
        }
    }
    if relevant.is_empty() {
        return Ok(None);
    }
    if !relevant.iter().any(|p| p == "Cargo.lock") || !repo_root.join("Cargo.lock").is_file() {
        return Ok(Some(pending_supply_chain_gate(relevant)));
    }

    let check = Command::new("cargo").arg("audit").arg("--version").output();
    let audit_available = check.as_ref().map(|o| o.status.success()).unwrap_or(false);

    if !audit_available {
        return Ok(Some(pending_supply_chain_gate(relevant)));
    }

    let audit_output = Command::new("cargo")
        .args(["audit", "--json"])
        .current_dir(repo_root)
        .output();

    let output = match audit_output {
        Ok(o) => o,
        Err(_) => return Ok(Some(pending_supply_chain_gate(relevant))),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(Some(audited_supply_chain_gate(
        relevant,
        &stdout,
        output.status.success(),
    )))
}

fn audited_supply_chain_gate(
    relevant: Vec<String>,
    stdout: &str,
    audit_succeeded: bool,
) -> SupplyChainGate {
    let (vulnerabilities, advisory_db_version, status) = parse_audit_output(stdout);
    if status == GateStatus::Pending || (!audit_succeeded && status == GateStatus::Pass) {
        return pending_supply_chain_gate(relevant);
    }
    let status = if status == GateStatus::Pass && relevant.len() > 1 {
        GateStatus::Pending
    } else {
        status
    };

    SupplyChainGate {
        meta: GateMeta {
            status,
            source: EvidenceSource::RanLocal,
            commit_match: CommitMatch::Unknown,
            scope: ScopeCoverage {
                ratio: 1.0 / relevant.len() as f64,
                relevant,
                tested: vec!["Cargo.lock".to_string()],
                lines_relevant: None,
                lines_tested: None,
            },
            evidence_commit: None,
            evidence_generated_at_ms: None,
        },
        vulnerabilities,
        denied: Vec::new(),
        advisory_db_version,
    }
}

fn pending_supply_chain_gate(relevant: Vec<String>) -> SupplyChainGate {
    SupplyChainGate {
        meta: GateMeta {
            status: GateStatus::Pending,
            source: EvidenceSource::RanLocal,
            commit_match: CommitMatch::Unknown,
            scope: ScopeCoverage {
                relevant,
                tested: Vec::new(),
                ratio: 0.0,
                lines_relevant: None,
                lines_tested: None,
            },
            evidence_commit: None,
            evidence_generated_at_ms: None,
        },
        vulnerabilities: Vec::new(),
        denied: Vec::new(),
        advisory_db_version: None,
    }
}

fn parse_audit_output(stdout: &str) -> (Vec<Vulnerability>, Option<String>, GateStatus) {
    let parsed: Result<AuditOutput, _> = serde_json::from_str(stdout);

    match parsed {
        Ok(audit) => {
            let db_version = audit.database.and_then(|db| db.last_commit.or(db.version));

            let Some(entries) = audit.vulnerabilities.and_then(|v| v.list) else {
                return (Vec::new(), db_version, GateStatus::Pending);
            };
            let vulns: Vec<Vulnerability> = entries
                .into_iter()
                .map(|entry| {
                    let advisory = entry.advisory.unwrap_or_default();
                    Vulnerability {
                        id: advisory.id.unwrap_or_default(),
                        package: entry.package.and_then(|p| p.name).unwrap_or_default(),
                        severity: advisory.severity.unwrap_or_else(|| "unknown".to_string()),
                        title: advisory.title.unwrap_or_default(),
                    }
                })
                .collect();

            // RustSec advisories carry an optional CVSS vector, not a severity
            // word, and cargo-audit rejects every listed vulnerability. Only an
            // explicit lower severity may soften that verdict.
            let status = if vulns.is_empty() {
                GateStatus::Pass
            } else if vulns.iter().all(|v| {
                matches!(
                    v.severity.to_ascii_lowercase().as_str(),
                    "low" | "medium" | "moderate"
                )
            }) {
                GateStatus::Warn
            } else {
                GateStatus::Fail
            };

            (vulns, db_version, status)
        }
        Err(_) => (Vec::new(), None, GateStatus::Pending),
    }
}

#[derive(Deserialize)]
struct AuditOutput {
    database: Option<AuditDatabase>,
    vulnerabilities: Option<AuditVulnerabilities>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct AuditDatabase {
    last_commit: Option<String>,
    version: Option<String>,
}

#[derive(Deserialize)]
struct AuditVulnerabilities {
    list: Option<Vec<AuditVulnEntry>>,
}

#[derive(Deserialize)]
struct AuditVulnEntry {
    advisory: Option<AuditAdvisory>,
    package: Option<AuditPackage>,
}

#[derive(Default, Deserialize)]
struct AuditAdvisory {
    id: Option<String>,
    severity: Option<String>,
    title: Option<String>,
}

#[derive(Deserialize)]
struct AuditPackage {
    name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{audited_supply_chain_gate, parse_audit_output, pending_supply_chain_gate};
    use tokmd_types::cockpit::GateStatus;

    #[test]
    fn pending_gate_records_cargo_lock_as_untested() {
        let gate = pending_supply_chain_gate(vec!["Cargo.lock".to_owned()]);

        assert_eq!(gate.meta.status, GateStatus::Pending);
        assert_eq!(gate.meta.scope.relevant, vec!["Cargo.lock"]);
        assert!(gate.meta.scope.tested.is_empty());
        assert_eq!(gate.meta.scope.ratio, 0.0);
    }

    #[test]
    fn parse_audit_output_fails_for_high_or_critical_vulnerabilities() {
        let (vulns, db_version, status) = parse_audit_output(
            r#"{
  "database": { "advisory-count": 1, "version": "2026-05-08" },
  "vulnerabilities": {
    "found": true,
    "count": 1,
    "list": [
      {
        "advisory": { "id": "RUSTSEC-0000-0000", "severity": "high", "title": "bad" },
        "package": { "name": "example" }
      }
    ]
  }
}"#,
        );

        assert_eq!(status, GateStatus::Fail);
        assert_eq!(db_version.as_deref(), Some("2026-05-08"));
        assert_eq!(vulns.len(), 1);
        assert_eq!(vulns[0].package, "example");
    }

    /// Trimmed from `cargo audit --json` for a lockfile holding smallvec 1.6.0.
    const REAL_AUDIT_OUTPUT: &str = r#"{
  "database": {
    "advisory-count": 1691,
    "last-commit": "bc59f0e1a3b483937cc168f612e1fee83e0216ec",
    "last-updated": "2026-12-24T13:07:25+01:00"
  },
  "vulnerabilities": {
    "found": true,
    "count": 1,
    "list": [
      {
        "advisory": {
          "id": "RUSTSEC-2021-0003",
          "package": "smallvec",
          "title": "Buffer overflow in SmallVec::insert_many",
          "cvss": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H"
        },
        "package": { "name": "smallvec", "version": "1.6.0" }
      }
    ]
  }
}"#;

    #[test]
    fn real_audit_findings_fail_the_gate_and_stay_in_the_receipt() {
        let gate =
            audited_supply_chain_gate(vec!["Cargo.lock".to_owned()], REAL_AUDIT_OUTPUT, false);

        assert_eq!(gate.meta.status, GateStatus::Fail);
        assert_eq!(gate.meta.scope.tested, vec!["Cargo.lock"]);
        let found: Vec<_> = gate
            .vulnerabilities
            .iter()
            .map(|v| (v.id.as_str(), v.package.as_str(), v.severity.as_str()))
            .collect();
        assert_eq!(found, [("RUSTSEC-2021-0003", "smallvec", "unknown")]);
        assert_eq!(
            gate.advisory_db_version.as_deref(),
            Some("bc59f0e1a3b483937cc168f612e1fee83e0216ec")
        );
    }

    #[test]
    fn an_unsuccessful_audit_without_findings_is_not_a_pass() {
        let clean = r#"{"vulnerabilities":{"list":[]}}"#;
        let status = |succeeded| {
            audited_supply_chain_gate(vec!["Cargo.lock".to_owned()], clean, succeeded)
                .meta
                .status
        };

        assert_eq!(status(true), GateStatus::Pass);
        assert_eq!(status(false), GateStatus::Pending);
    }

    #[test]
    fn a_listed_entry_without_advisory_details_is_not_dropped() {
        let (vulns, _, status) =
            parse_audit_output(r#"{"vulnerabilities":{"list":[{"package":{"name":"example"}}]}}"#);

        assert_eq!(status, GateStatus::Fail);
        assert!(vulns.iter().map(|v| v.package.as_str()).eq(["example"]));
    }

    #[test]
    fn parse_audit_output_warns_for_medium_vulnerabilities() {
        let (_vulns, _db_version, status) = parse_audit_output(
            r#"{
  "vulnerabilities": {
    "list": [
      {
        "advisory": { "id": "RUSTSEC-0000-0001", "severity": "medium", "title": "watch" },
        "package": { "name": "example" }
      }
    ]
  }
}"#,
        );

        assert_eq!(status, GateStatus::Warn);
    }

    #[test]
    fn parse_audit_output_passes_when_no_vulnerabilities_are_listed() {
        let (vulns, db_version, status) = parse_audit_output(
            r#"{
  "database": { "version": "2026-05-08" },
  "vulnerabilities": { "found": false, "count": 0, "list": [] }
}"#,
        );

        assert_eq!(status, GateStatus::Pass);
        assert_eq!(db_version.as_deref(), Some("2026-05-08"));
        assert!(vulns.is_empty());
    }

    #[test]
    fn a_missing_audit_inventory_is_not_an_empty_inventory() {
        for payload in ["{}", r#"{"vulnerabilities":{}}"#] {
            assert_eq!(parse_audit_output(payload).2, GateStatus::Pending);
        }
    }

    #[test]
    fn parse_audit_output_marks_malformed_json_pending() {
        let (vulns, db_version, status) = parse_audit_output("not json");

        assert_eq!(status, GateStatus::Pending);
        assert!(db_version.is_none());
        assert!(vulns.is_empty());
    }
}
