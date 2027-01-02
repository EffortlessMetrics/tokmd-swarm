#![cfg(feature = "git")]
mod common;

#[path = "support/bundle_checks.rs"]
mod bundle_checks;
#[path = "support/handoff_map.rs"]
mod handoff_map;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/selection.rs"]
mod selection;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

#[test]
fn test_handoff_creates_expected_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_output");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    // Verify core artifacts exist
    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("map.jsonl").exists());
    assert!(out_dir.join("intelligence.json").exists());
    assert!(out_dir.join("code.txt").exists());
    assert!(out_dir.join("work-order.md").exists());

    Ok(())
}

#[test]
fn test_handoff_manifest_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_json");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&manifest_content).context("manifest.json should be valid JSON")?;

    // Verify required fields
    assert_eq!(parsed["schema_version"].as_u64(), Some(5));
    assert!(parsed["generated_at_ms"].is_number());
    assert!(parsed["tool"]["name"].as_str() == Some("tokmd"));
    assert!(parsed["mode"].as_str() == Some("handoff"));
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["output_dir"].is_string());
    assert!(parsed["capabilities"].is_array());
    assert!(parsed["artifacts"].is_array());
    assert!(parsed["included_files"].is_array());
    assert!(parsed["excluded_paths"].is_array());
    assert!(parsed["excluded_patterns"].is_array());

    bundle_checks::verify(
        &out_dir,
        &parsed,
        &[
            ("manifest", "manifest.json"),
            ("code", "code.txt"),
            ("map", "map.jsonl"),
            ("work-order", "work-order.md"),
            ("intelligence", "intelligence.json"),
        ],
    )?;
    let paths = selection::selected(&parsed, false)?;
    assert_eq!(parsed["total_files"], paths.len() as u64);
    let map = fs::read_to_string(out_dir.join("map.jsonl"))?;
    handoff_map::check(&map, &paths.iter().map(String::as_str).collect::<Vec<_>>())?;
    let code = fs::read_to_string(out_dir.join("code.txt"))?;
    bundle_checks::verify_text(&code, &paths, common::fixture_root())?;
    Ok(())
}

#[test]
fn test_handoff_links_review_and_proof_artifacts() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_links");
    let review_dir = dir.path().join("review");
    let proof_dir = dir.path().join("proof");
    fs::create_dir_all(&review_dir)?;
    fs::create_dir_all(&proof_dir)?;

    fs::write(review_dir.join("comment.md"), "summary")?;
    fs::write(review_dir.join("review-map.md"), "review map")?;
    fs::write(
        review_dir.join("review-map.json"),
        r#"{
          "schema":"tokmd.review_map.v1",
          "item_count":1,
          "evidence":{
            "summary":{
              "available":2,
              "missing":1,
              "degraded":0,
              "stale":0,
              "skipped":0,
              "unavailable":1
            }
          },
          "items":[
            {
              "path":"docs/handoff.md",
              "reason":"handoff behavior changed"
            }
          ]
        }"#,
    )?;
    fs::write(review_dir.join("evidence.json"), "{}")?;
    fs::write(review_dir.join("manifest.json"), "{}")?;
    fs::write(review_dir.join("cockpit.json"), "{}")?;

    let review_check = proof_dir.join("review-packet-check.json");
    let affected = proof_dir.join("affected.json");
    let proof_plan = proof_dir.join("proof-plan.json");
    let proof_route = proof_dir.join("proof-pack-route.json");
    fs::write(
        &review_check,
        r#"{
          "schema":"tokmd.review_packet_check.v1",
          "ok":true,
          "artifact_count":7,
          "hashes_verified":7,
          "artifacts":[
            {
              "id":"cockpit",
              "path":"cockpit.json",
              "schema":"tokmd.cockpit_receipt.v3",
              "media_type":"application/json",
              "hash_algo":"blake3",
              "hash":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            },
            {
              "id":"proof-route",
              "path":"proof/proof-pack-route.json",
              "schema":"tokmd.proof_pack_route.v1",
              "media_type":"application/json",
              "hash_algo":"blake3",
              "hash":"fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
            }
          ]
        }"#,
    )?;
    fs::write(
        &affected,
        r#"{
          "schema":"tokmd.affected.v1",
          "changed_files":["docs/handoff.md"],
          "scopes":[{"name":"user_guides"}],
          "unknown_files":["docs/unrouted.md"]
        }"#,
    )?;
    fs::write(
        &proof_plan,
        r#"{
          "schema":"tokmd.proof_plan.v1",
          "commands":[
            {"command":"cargo xtask docs --check","required":true},
            {"command":"cargo xtask proof --profile affected --plan","required":false}
          ]
        }"#,
    )?;
    fs::write(
        &proof_route,
        r#"{
          "schema":"tokmd.proof_pack_route.v1",
          "schema_version":5,
          "changed_files":[
            {
              "changed_file":"docs/handoff.md",
              "path":"docs/handoff.md",
              "surface":"handoff_review_packet",
              "required_packs":["handoff_review_packet"],
              "proof_packs":["handoff_review_packet"],
              "reason":"manifest_match",
              "policy":"blocking",
              "lanes":["docs_check"],
              "deep_lanes":["proptest_smoke"]
            }
          ],
          "unmatched_files":["docs/unrouted.md"],
          "summary":{
            "changed_file_count":2,
            "routed_file_count":1,
            "unmatched_file_count":1,
            "skipped_lane_count":1,
            "skipped_reason_counts":{"deep_lane_requires_label":1}
          },
          "skipped_by_policy":[
            {
              "lane":"proptest_smoke",
              "status":"skipped_by_policy",
              "reason":"deep_lane_requires_label",
              "matched_files":["docs/handoff.md"],
              "lane_kind":"property",
              "tier":"risk-gated",
              "blocking":true,
              "expensive":false,
              "required_labels":["property-tests"],
              "estimated_lem":8,
              "estimate_source":"static"
            }
          ]
        }"#,
    )?;

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--review-packet-dir")
        .arg(&review_dir)
        .arg("--review-packet-check")
        .arg(&review_check)
        .arg("--affected")
        .arg(&affected)
        .arg("--proof-plan")
        .arg(&proof_plan)
        .arg("--proof-route")
        .arg(&proof_route)
        .assert()
        .success();

    let review_links: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("review-links.json"))?)?;
    assert_eq!(
        review_links["schema"].as_str(),
        Some("tokmd.handoff_review_links.v1")
    );
    assert_eq!(review_links["semantics"]["copied"].as_bool(), Some(false));
    assert_eq!(
        review_links["review_packet_check"]["exists"].as_bool(),
        Some(true)
    );
    assert!(
        review_links["artifacts"]
            .as_array()
            .context("expected array")?
            .iter()
            .any(|entry| entry["name"] == "review_map_md" && entry["exists"] == true)
    );

    let proof_links: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("proof-links.json"))?)?;
    assert_eq!(
        proof_links["schema"].as_str(),
        Some("tokmd.handoff_proof_links.v1")
    );
    assert!(
        proof_links["artifacts"]
            .as_array()
            .context("expected array")?
            .iter()
            .any(|entry| entry["name"] == "proof_plan" && entry["exists"] == true)
    );
    assert!(
        proof_links["artifacts"]
            .as_array()
            .context("expected array")?
            .iter()
            .any(|entry| entry["name"] == "proof_route" && entry["exists"] == true)
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json"))?)?;
    let artifacts = manifest
        .get("artifacts")
        .context("missing artifacts")?
        .as_array()
        .context("expected an array")?;
    assert!(
        artifacts
            .iter()
            .any(|entry| entry["path"] == "review-links.json")
    );
    assert!(
        artifacts
            .iter()
            .any(|entry| entry["path"] == "proof-links.json")
    );

    let work_order = fs::read_to_string(out_dir.join("work-order.md"))?;
    assert!(work_order.contains("review-links.json"));
    assert!(work_order.contains("proof-links.json"));
    assert!(!work_order.contains("Read `work-order.md`"));
    assert!(
        work_order.contains("Treat linked review and proof receipts as external evidence handles")
    );
    assert!(work_order.contains("## Linked Evidence Summary"));
    assert!(work_order.contains("Review packet verifier: ok=true"));
    assert!(work_order.contains("Verified packet-local proof artifact(s): 1"));
    assert!(
        work_order.contains(
            "`proof/proof-pack-route.json` (tokmd.proof_pack_route.v1, application/json)"
        )
    );
    assert!(work_order.contains(
        "Verified packet-local proof artifacts are hash/inventory evidence, not proof execution."
    ));
    assert!(work_order.contains("Review map: 1 item(s)"));
    assert!(work_order.contains("`docs/handoff.md`: handoff behavior changed"));
    assert!(work_order.contains(
        "Proof route reports 2 changed file(s), 1 routed file(s), 1 unmatched file(s), and 1 skipped lane(s)."
    ));
    assert!(
        work_order.contains("`docs/handoff.md` -> `handoff_review_packet` (handoff_review_packet)")
    );
    assert_sections_in_order(
        &work_order,
        &[
            "## Changed Surfaces",
            "## Linked Evidence",
            "## Linked Evidence Summary",
            "## Review Evidence",
            "## Proof Expectations",
            "## Missing / Stale / Degraded Evidence",
            "## Included Files",
            "## Agent Stop Conditions",
            "## Agent Guardrails",
        ],
    )?;
    assert!(work_order.contains("Changed files to inspect first:"));
    assert!(work_order.contains("Review packet verifier: linked and ok."));
    assert!(work_order.contains("Run expected proof before claiming done:"));
    assert!(work_order.contains("Review evidence missing: 1"));
    assert!(work_order.contains("Review evidence unavailable: 1"));
    assert!(
        work_order.contains("Affected proof: 1 changed file(s), 1 scope(s), 1 unknown file(s)")
    );
    assert!(work_order.contains(
        "Proof route: schema v5, 2 changed file(s), 1 routed, 1 unmatched, 1 skipped lane(s)"
    ));
    assert!(work_order.contains("Skipped reasons: deep_lane_requires_label=1"));
    assert!(
        work_order.contains("`proptest_smoke`: deep_lane_requires_label, blocking, 8 LEM, static")
    );
    assert!(
        work_order
            .contains("Proof route: 1 routed file(s), 1 unmatched file(s), 1 skipped lane(s).")
    );
    assert!(work_order.contains("Proof plan: 2 command(s), 1 required, 1 advisory"));
    assert!(work_order.contains(
        "Proof route skipped 1 blocking lane(s) by policy; do not treat them as executed proof."
    ));
    assert!(work_order.contains("A proof plan is planned evidence, not execution proof."));
    assert!(work_order.contains(
        "Treat proof routes as selection and skip-policy receipts, not execution proof."
    ));
    assert!(work_order.contains(
        "Affected proof has 1 unknown file(s); update proof routing before trusting scoped proof."
    ));
    assert!(work_order.contains(
        "Proof route has 1 unmatched file(s); update CI route ownership before trusting scoped proof."
    ));
    assert!(work_order.contains(
        "Proof route skipped 1 lane(s) by policy; audit skipped reasons before claiming broader proof."
    ));
    assert!(
        work_order.contains(
            "Stop if the linked review-packet verifier is missing, unreadable, or failing."
        )
    );
    assert!(
        work_order
            .contains("Stop before claiming proof if affected routing still has unknown files.")
    );
    assert!(
        work_order.contains(
            "Stop before claiming routed proof if proof-route receipt has unmatched files."
        )
    );
    assert!(work_order.contains(
        "Stop before claiming full blocking proof until skipped blocking route lanes are run, label-requested, or explicitly deferred."
    ));
    assert!(work_order.contains(
        "Stop before claiming done until required proof commands are run or explicitly deferred."
    ));
    assert!(
        work_order.contains(
            "Treat missing, stale, degraded, skipped, or unavailable evidence as work to resolve, not as passing proof."
        )
    );

    Ok(())
}

#[test]
fn test_handoff_links_evidence_packet_review_priority() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_evidence_packet");
    let sensor_dir = dir.path().join("sensors").join("tokmd");
    fs::create_dir_all(&sensor_dir)?;

    let evidence_packet = sensor_dir.join("manifest.json");
    fs::write(
        &evidence_packet,
        r#"{
          "schema":"tokmd.evidence-packet/v1",
          "tokmd_version":"1.12.0",
          "preset":"bun-ub",
          "base":"origin/main",
          "head":"HEAD",
          "paths":["src/runtime/api/MarkdownObject.rs"],
          "status":"partial",
          "artifacts":{
            "analyze_md":"sensors/tokmd/analyze.md",
            "analyze_json":"sensors/tokmd/analyze.json",
            "context_md":"sensors/tokmd/context.md",
            "syntax_json":"sensors/tokmd/syntax.json"
          },
          "review_priority":[
            {
              "rank":1,
              "path":"src/runtime/api/MarkdownObject.rs",
              "category":"panic_seam",
              "severity":"high",
              "score":95,
              "kind":"expect_call",
              "reason":"panic-like seam near review scope",
              "evidence":"expect",
              "refs":["sensors/tokmd/syntax.json#/receipts/0/review_signals/1"]
            }
          ],
          "warnings":["syntax_json status is partial"],
          "errors":[],
          "non_claims":[
            "bun-ub packages review evidence; it does not prove UB exists or is absent"
          ],
          "reproduce":[
            "tokmd analyze --preset bun-ub --format json --effort-base-ref origin/main --effort-head-ref HEAD --no-progress src/runtime/api/MarkdownObject.rs > sensors/tokmd/analyze.json",
            "tokmd context --budget 64000 src/runtime/api/MarkdownObject.rs > sensors/tokmd/context.md",
            "tokmd syntax --no-progress src/runtime/api/MarkdownObject.rs > sensors/tokmd/syntax.json",
            "tokmd evidence-packet --base origin/main --head HEAD src/runtime/api/MarkdownObject.rs"
          ]
        }"#,
    )?;

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--evidence-packet")
        .arg(&evidence_packet)
        .assert()
        .success();

    let packet_links: serde_json::Value = serde_json::from_str(&fs::read_to_string(
        out_dir.join("evidence-packet-links.json"),
    )?)?;
    assert_eq!(
        packet_links["schema"].as_str(),
        Some("tokmd.handoff_evidence_packet_links.v1")
    );
    assert_eq!(packet_links["semantics"]["copied"].as_bool(), Some(false));
    assert_eq!(
        packet_links["evidence_packet"]["exists"].as_bool(),
        Some(true)
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json"))?)?;
    assert!(
        manifest["artifacts"]
            .as_array()
            .context("expected array")?
            .iter()
            .any(|entry| entry["path"] == "evidence-packet-links.json")
    );

    let work_order = fs::read_to_string(out_dir.join("work-order.md"))?;
    assert!(work_order.contains("evidence-packet-links.json"));
    assert!(work_order.contains("Evidence packet manifest"));
    assert!(work_order.contains("Evidence packet: status=partial preset=bun-ub"));
    assert!(work_order.contains("Review priority:"));
    assert!(work_order.contains(
        "`src/runtime/api/MarkdownObject.rs`: panic_seam/high score 95 - panic-like seam near review scope"
    ));
    assert!(work_order.contains("Evidence packet warning: syntax_json status is partial"));
    assert!(work_order.contains(
        "Evidence packet status is partial; acknowledge limitations before using it as complete evidence."
    ));
    assert!(work_order.contains(
        "Stop before claiming complete review evidence until linked evidence packet warnings are acknowledged or resolved."
    ));

    Ok(())
}

#[test]
fn test_handoff_discovers_packet_local_proof_route() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_packet_route");
    let review_dir = dir.path().join(if cfg!(unix) {
        r"native\review"
    } else {
        "review"
    });
    let packet_proof_dir = review_dir.join("proof");
    fs::create_dir_all(&packet_proof_dir)?;
    let packet_route = packet_proof_dir.join("proof-pack-route.json");
    fs::write(&packet_route, proof_route_json("packet_local_route"))?;

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--review-packet-dir")
        .arg(&review_dir)
        .assert()
        .success();

    let proof_links: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("proof-links.json"))?)?;
    assert_proof_route_link(&proof_links, &packet_route)?;

    let work_order = fs::read_to_string(out_dir.join("work-order.md"))?;
    assert!(work_order.contains("packet_local_route"));
    assert!(work_order.contains(
        "Proof route: schema v5, 1 changed file(s), 1 routed, 0 unmatched, 0 skipped lane(s)"
    ));
    assert!(work_order.contains(
        "Treat proof routes as selection and skip-policy receipts, not execution proof."
    ));

    Ok(())
}

#[test]
fn test_handoff_explicit_proof_route_overrides_packet_local_route() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_explicit_route");
    let review_dir = dir.path().join("review");
    let packet_proof_dir = review_dir.join("proof");
    let proof_dir = dir.path().join("proof");
    fs::create_dir_all(&packet_proof_dir)?;
    fs::create_dir_all(&proof_dir)?;
    fs::write(
        packet_proof_dir.join("proof-pack-route.json"),
        proof_route_json("packet_local_route"),
    )?;
    let explicit_route = proof_dir.join("proof-pack-route.json");
    fs::write(&explicit_route, proof_route_json("explicit_route"))?;

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--review-packet-dir")
        .arg(&review_dir)
        .arg("--proof-route")
        .arg(&explicit_route)
        .assert()
        .success();

    let proof_links: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("proof-links.json"))?)?;
    assert_proof_route_link(&proof_links, &explicit_route)?;

    let work_order = fs::read_to_string(out_dir.join("work-order.md"))?;
    assert!(work_order.contains("explicit_route"));
    assert!(!work_order.contains("packet_local_route"));

    Ok(())
}

fn proof_route_json(surface: &str) -> String {
    format!(
        r#"{{
          "schema":"tokmd.proof_pack_route.v1",
          "schema_version":5,
          "changed_files":[
            {{
              "changed_file":"docs/handoff.md",
              "path":"docs/handoff.md",
              "surface":"{surface}",
              "required_packs":["{surface}"],
              "proof_packs":["{surface}"],
              "reason":"manifest_match",
              "policy":"blocking",
              "lanes":["docs_check"],
              "deep_lanes":[]
            }}
          ],
          "unmatched_files":[],
          "summary":{{
            "changed_file_count":1,
            "routed_file_count":1,
            "unmatched_file_count":0,
            "skipped_lane_count":0,
            "skipped_reason_counts":{{}}
          }},
          "skipped_by_policy":[]
        }}"#
    )
}

fn assert_proof_route_link(
    proof_links: &serde_json::Value,
    proof_route: &Path,
) -> anyhow::Result<()> {
    assert_eq!(
        proof_links["schema"].as_str(),
        Some("tokmd.handoff_proof_links.v1")
    );
    // Proof links retain absolute roots. Only native separators become '/'.
    let native = proof_route.to_str().context("proof route must be UTF-8")?;
    let expected_path = if cfg!(windows) {
        native.replace('\\', "/")
    } else {
        native.to_owned()
    };
    let route = proof_links
        .get("artifacts")
        .context("missing artifacts")?
        .as_array()
        .context("expected an array")?
        .iter()
        .find(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some("proof_route"))
        .context("proof route link should be present")?;
    assert_eq!(route["path"].as_str(), Some(expected_path.as_str()));
    assert_eq!(route["exists"].as_bool(), Some(true));

    Ok(())
}

fn assert_sections_in_order(mut content: &str, sections: &[&str]) -> anyhow::Result<()> {
    for section in sections {
        let (_, rest) = content
            .split_once(section)
            .with_context(|| format!("missing or out-of-order section {section}"))?;
        content = rest;
    }
    Ok(())
}

#[test]
fn test_handoff_intelligence_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_intel");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    let intel_content = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let parsed: serde_json::Value =
        serde_json::from_str(&intel_content).context("intelligence.json should be valid JSON")?;

    // Verify required fields
    assert!(parsed["tree"].is_string());
    assert!(parsed["tree_depth"].is_number());
    assert!(parsed["warnings"].is_array());
    assert!(parsed.get("schema_version").is_none());
    assert!(parsed.get("generated_at_ms").is_none());
    assert!(parsed.get("capabilities").is_none());

    Ok(())
}

#[test]
fn test_handoff_excludes_output_dir_from_scan() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("main.rs"), "fn main() {}")?;

    let out_dir = root.join(".handoff");
    fs::create_dir_all(&out_dir)?;
    fs::write(out_dir.join("should_skip.rs"), "fn skip() {}")?;

    let mut cmd = tokmd_cmd();
    cmd.current_dir(root);
    cmd.arg("handoff")
        .arg(root)
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--force")
        .assert()
        .success();

    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_content)?;
    let excluded = parsed
        .get("excluded_paths")
        .context("missing excluded_paths")?
        .as_array()
        .context("expected an array")?;
    assert!(
        excluded.iter().any(|p| p["path"] == ".handoff"),
        "manifest should record output dir exclusion"
    );

    let map_content = fs::read_to_string(out_dir.join("map.jsonl"))?;
    assert!(
        !map_content.contains("should_skip.rs"),
        "map should not include files from output directory"
    );

    Ok(())
}

#[test]
fn test_handoff_budget_enforcement() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_budget");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--budget")
        .arg("1k") // Small budget
        .assert()
        .success();

    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_content)?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;

    // Verify budget not exceeded
    assert!(
        used <= budget,
        "used_tokens ({}) should not exceed budget_tokens ({})",
        used,
        budget
    );

    Ok(())
}

#[test]
fn test_handoff_graceful_no_git() -> anyhow::Result<()> {
    // Run with --no-git flag
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_no_git");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--no-git")
        .assert()
        .success();

    // Verify all artifacts still created
    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("map.jsonl").exists());
    assert!(out_dir.join("intelligence.json").exists());
    assert!(out_dir.join("code.txt").exists());
    assert!(out_dir.join("work-order.md").exists());

    // Verify capabilities show git as skipped
    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_content)?;

    let caps = parsed
        .get("capabilities")
        .context("missing capabilities")?
        .as_array()
        .context("expected an array")?;
    let git_cap = caps
        .iter()
        .find(|c| c.get("name").and_then(serde_json::Value::as_str) == Some("git"))
        .context("missing expected row")?;
    assert_eq!(git_cap["status"], "skipped");

    Ok(())
}

#[test]
fn test_handoff_directory_already_exists_without_force() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_exists");

    // First run - should succeed
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    // Second run without --force - should fail
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .failure()
        .stderr(predicate::str::contains("not empty").or(predicate::str::contains("--force")));

    Ok(())
}

#[test]
fn test_handoff_force_overwrites() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_force");

    // First run
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    // Second run with --force - should succeed
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--force")
        .assert()
        .success();

    Ok(())
}

#[test]
fn test_handoff_preset_minimal() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_minimal");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--preset")
        .arg("minimal")
        .assert()
        .success();

    let intel_content = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&intel_content)?;

    // Minimal preset should have tree but not complexity or derived
    assert!(parsed["tree"].is_string());
    assert!(parsed["complexity"].is_null());
    assert!(parsed["derived"].is_null());

    Ok(())
}

#[test]
fn test_handoff_preset_standard() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_standard");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--preset")
        .arg("standard")
        .assert()
        .success();

    let intel_content = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&intel_content)?;

    // Standard preset should have tree, complexity, and derived
    assert!(parsed["tree"].is_string());
    assert!(parsed["complexity"].is_object());
    assert!(parsed["derived"].is_object());

    Ok(())
}

#[test]
fn test_handoff_map_jsonl_format() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_map");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    let map = fs::read_to_string(out_dir.join("map.jsonl"))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(out_dir.join("manifest.json"))?)?;
    let paths = selection::selected(&manifest, false)?;
    assert_eq!(manifest["total_files"], paths.len() as u64);
    handoff_map::check(&map, &paths.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
}

#[test]
fn test_handoff_code_txt_has_content() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_code");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .assert()
        .success();

    let code_content = fs::read_to_string(out_dir.join("code.txt"))?;

    // code.txt should have file markers
    assert!(
        code_content.contains("// ==="),
        "code.txt should contain file markers"
    );

    Ok(())
}

#[test]
fn test_handoff_compress_strips_blanks() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir_normal = dir.path().join("handoff_normal");
    let out_dir_compress = dir.path().join("handoff_compress");

    // Run without compress
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir_normal)
        .assert()
        .success();

    // Run with compress
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir_compress)
        .arg("--compress")
        .assert()
        .success();

    for root in [&out_dir_normal, &out_dir_compress] {
        let text = fs::read_to_string(root.join("code.txt"))?;
        assert!(text.contains("// === src/main.rs ==="));
        assert!(text.contains("Hello, world!"));
    }
    let normal_size = fs::metadata(out_dir_normal.join("code.txt"))?.len();
    let compress_size = fs::metadata(out_dir_compress.join("code.txt"))?.len();

    // Compressed should be smaller or equal (depends on blank line count in source)
    assert!(
        compress_size <= normal_size,
        "Compressed ({}) should be <= normal ({})",
        compress_size,
        normal_size
    );

    Ok(())
}

#[test]
fn test_handoff_strategy_greedy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_greedy");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--strategy")
        .arg("greedy")
        .assert()
        .success();

    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_content)?;

    assert_eq!(parsed["strategy"].as_str(), Some("greedy"));

    Ok(())
}

#[test]
fn test_handoff_strategy_spread() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_spread");

    let mut cmd = tokmd_cmd();
    cmd.arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--strategy")
        .arg("spread")
        .assert()
        .success();

    let manifest_content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest_content)?;

    assert_eq!(parsed["strategy"].as_str(), Some("spread"));

    Ok(())
}

#[test]
fn handoff_map_keeps_unselected_parents_while_code_respects_the_budget() -> anyhow::Result<()> {
    let temp = tempdir()?;
    let input = temp.path().join("input");
    fs::create_dir_all(input.join(".git"))?;
    for name in ["a", "b", "c"] {
        fs::write(
            input.join(format!("{name}.rs")),
            format!("fn {name}() {{}}\n"),
        )?;
    }
    for (budget, expected) in [(20_u64, "ab"), (100, "abc")] {
        let output = temp.path().join(budget.to_string());
        Command::from_std(receipt_cmd::command(&input))
            .args([
                "handoff",
                "--no-git",
                "--rank-by",
                "code",
                "--strategy",
                "greedy",
                "--max-file-pct",
                "1",
                "--budget",
            ])
            .arg(budget.to_string())
            .arg("--out-dir")
            .arg(&output)
            .assert()
            .success();
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(output.join("manifest.json"))?)?;
        let map = fs::read_to_string(output.join("map.jsonl"))?;
        handoff_map::check(&map, &["a.rs", "b.rs", "c.rs"])?;
        assert_eq!(manifest["total_files"], 3);
        assert_eq!(manifest["budget_tokens"], budget);
        assert_eq!(manifest["bundled_files"], expected.len() as u64);
        assert_eq!(manifest["used_tokens"], (expected.len() * 10) as u64);
        let selected = manifest
            .get("included_files")
            .and_then(serde_json::Value::as_array)
            .context("missing selected files")?;
        assert_eq!(selected.len(), expected.len());
        let mut payload = String::new();
        for (row, name) in selected.iter().zip(expected.chars()) {
            assert_eq!(row["path"], format!("{name}.rs"));
            assert_eq!(row["tokens"], 10);
            payload.push_str(&format!("// === {name}.rs ===\nfn {name}() {{}}\n\n"));
        }
        assert_eq!(fs::read_to_string(output.join("code.txt"))?, payload);
    }
    Ok(())
}
