//! Offline provider boundary. No CLI input can select this provider or authenticate its values.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const TAG: &str = "v1.15.1";
const BODY: &str = "# tokmd 1.15.1\n\nReviewed notes.\n";
const VERSION: &str = "1.15.1";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TREE: &str = "cccccccccccccccccccccccccccccccccccccccc";
const SWARM_HEAD: &str = "dddddddddddddddddddddddddddddddddddddddd";
const REPO: &str = "repos/EffortlessMetrics/tokmd";
const RUNS: &str = "repos/EffortlessMetrics/tokmd/actions/runs";
const START: &str = "2026-10-11T01:00:00Z";
const END: &str = "2026-10-11T01:10:00Z";
const UP: &str = "2026-10-11T01:06:00Z";
const PROMOTED: &str = "2026-10-11T01:12:00Z";
const HASH: &str = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn digest_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
fn sha(bytes: &[u8]) -> String {
    format!("sha256:{}", digest_hex(bytes))
}

fn zip(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(name.as_str(), SimpleFileOptions::default())?;
        w.write_all(&data)?;
    }
    Ok(w.finish()?.into_inner())
}

struct Mock {
    json: BTreeMap<String, Value>,
    bytes: BTreeMap<String, Vec<u8>>,
    registry: bool,
    first_latest: std::cell::Cell<Option<Value>>,
    preflight: State,
    preflight_end: Option<&'static str>,
    moved: Option<&'static str>,
}

impl Evidence for Mock {
    fn json(&self, path: &str) -> Result<Value> {
        if path.ends_with("/releases/latest")
            && let Some(first) = self.first_latest.take()
        {
            return Ok(first);
        }
        self.json
            .get(path)
            .cloned()
            .with_context(|| format!("unplanned GET {path}"))
    }
    fn bytes(&self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.bytes
            .get(path)
            .filter(|d| d.len() <= max)
            .cloned()
            .context("unavailable download")
    }
    fn raw(&self, path: &str) -> Result<Vec<u8>> {
        let file = path
            .strip_prefix(&format!("{REPO}/contents/.github/workflows/"))
            .and_then(|tail| tail.strip_suffix(&format!("?ref={SHA}")))
            .context("unbound workflow")?;
        Ok(hosted::expected_workflow(file)?.to_vec())
    }
    fn tag(&self, tag: &str, source: &str) -> Result<()> {
        ensure!([TAG, "v1"].contains(&tag) && source == SHA && Some(tag) != self.moved);
        Ok(())
    }
    fn preflight(&self, _: &preflight::Manifest, version: &str) -> Result<preflight::Attempt> {
        ensure!(version == VERSION);
        Ok(preflight::Attempt {
            fact: fact(self.preflight, "simulated preflight component"),
            finished: self
                .preflight_end
                .filter(|_| self.preflight == State::Passed)
                .map(|x| hosted::time(&json!(x)))
                .transpose()?,
            body: (self.preflight == State::Passed).then(|| BODY.to_owned()),
        })
    }
    fn registry(&self, receipt: &Value) -> Result<bool> {
        ensure!(
            field(receipt, "schema") == "tokmd.publish_receipt.v3"
                && field(receipt, "schema_version") == 3
                && field(receipt, "state") == "complete"
                && receipt.pointer("/identity/source_commit") == Some(&json!(SHA))
        );
        Ok(self.registry)
    }
    fn image(&self, reference: &str, digest: &str) -> Result<()> {
        ensure!(
            [VERSION, "1", "1.15", "latest"].contains(&reference)
                && digest == HASH
                && Some(reference) != self.moved
        );
        Ok(())
    }
}

fn coordinates() -> Value {
    json!({"schema":"tokmd.release_components.v1","repository":PUBLIC,"source_sha":SHA,
        "source_tree":TREE,"publication_base_sha":BASE,"swarm_sha":SWARM_HEAD,"tag":TAG,
        "workspace_version":VERSION,
        "preflight":{"repository":PUBLIC,"tag":TAG,"source_sha":SHA,"affected_base_sha":BASE,
             "release_kind":"stable","run_id":10,"run_attempt":1,"job_id":11,"artifact_id":12,"artifact_digest":HASH}})
}

fn members() -> Vec<String> {
    vec!["tokmd".into(), "tokmd-types".into()]
}

fn published() -> Value {
    json!({"source_commit":SHA,"source_tree":TREE,"tag":TAG,"version":VERSION,"repository":PUBLIC,
        "run_id":"30","run_attempt":"2","members":members()})
}

fn extend(v: &Value, extra: Value) -> Result<Value> {
    let mut out = v.clone();
    out.as_object_mut()
        .context("missing object")?
        .extend(extra.as_object().context("missing extension")?.clone());
    Ok(out)
}

fn bundled_assets() -> BTreeMap<String, String> {
    [
        "tokmd-linux-amd64",
        "tokmd-linux-arm64",
        "tokmd-macos-amd64",
        "tokmd-macos-arm64",
        "tokmd-windows-amd64.exe",
        "checksums.txt",
        "completions.tar.gz",
        "tokmd-wasm-bundle-size.txt",
        "tokmd-wasm-v1.15.1.tar.gz",
        "tokmd-wasm-v1.15.1.sha256",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), digest_hex(name.as_bytes())))
    .collect()
}

fn consumer() -> Result<Value> {
    let assets = bundled_assets();
    let common = json!({"schema":"tokmd.release_consumer_smoke.v2","repository":PUBLIC,"source_commit":SHA,
        "expected_version":VERSION,"tag":TAG,"release_kind":"stable","run_id":"30","run_attempt":"2"});
    let mut rows = Vec::new();
    for platform in [
        "linux-amd64",
        "linux-arm64",
        "macos-amd64",
        "macos-arm64",
        "windows-amd64",
    ] {
        let file = format!(
            "tokmd-{platform}{}",
            if platform == "windows-amd64" {
                ".exe"
            } else {
                ""
            }
        );
        rows.push(extend(&common,json!({"kind":"binary","surface":format!("binary-{platform}"),
            "artifact":file,"observed_version":"tokmd 1.15.1","sha256":assets.get(&file),"status":"passed"}))?);
    }
    for entry in [
        json!({"kind":"release-assets","status":"passed","assets":assets,"checksums":"passed","attestations":"passed"}),
        json!({"kind":"action-container","status":"passed","digest":HASH,"observed_version":VERSION,"packet_status":"complete"}),
        json!({"kind":"action-binary","status":"passed","sha256":assets.get("tokmd-linux-amd64"),"observed_version":VERSION,"packet_status":"complete"}),
        json!({"kind":"wasm","status":"passed","sha256":assets.get("tokmd-wasm-v1.15.1.tar.gz")}),
        json!({"kind":"nix","status":"passed","observed_version":"tokmd 1.15.1"}),
    ] {
        rows.push(extend(&common, entry)?);
    }
    extend(&common, json!({"entries":rows,"overall":"passed"}))
}

impl Mock {
    fn new() -> Self {
        let mut api = Self {
            json: BTreeMap::new(),
            bytes: BTreeMap::new(),
            registry: true,
            first_latest: std::cell::Cell::default(),
            preflight: State::Passed,
            preflight_end: Some("2026-10-11T00:42:00Z"),
            moved: None,
        };
        for repo in [PUBLIC, SWARM] {
            api.json.insert(
                format!("repos/{repo}/branches/main"),
                json!({"name":"main","protected":true,"commit":{"sha":SHA}}),
            );
        }
        api.json.insert(
            format!("{REPO}/git/commits/{SHA}"),
            json!({"sha":SHA,"tree":{"sha":TREE},"parents":[{"sha":BASE},{"sha":SWARM_HEAD}]}),
        );
        api.json.insert(
            format!("{REPO}/git/commits/{SWARM_HEAD}"),
            json!({"sha":SWARM_HEAD,"tree":{"sha":TREE}}),
        );
        api.json.insert(
            format!("{REPO}/compare/{BASE}...{SWARM_HEAD}"),
            json!({"status":"ahead","behind_by":0,"merge_base_commit":{"sha":BASE}}),
        );
        let assets=bundled_assets().into_iter().map(|(name,hash)|json!({"name":name,"size":19,"digest":format!("sha256:{hash}"),"state":"uploaded"})).collect::<Vec<_>>();
        let release = json!({"tag_name":TAG,"draft":false,"prerelease":false,"id":300,"assets":assets,"body":BODY});
        api.json
            .insert(format!("{REPO}/releases/tags/{TAG}"), release.clone());
        api.json.insert(format!("{REPO}/releases/latest"), release);
        api
    }

    fn upload(
        &mut self,
        kind: Producer,
        id: u64,
        files: Vec<(&str, Value)>,
    ) -> Result<(Value, Value)> {
        let (run, start, uploaded, end) = match kind {
            Producer::Candidate => (
                20,
                "2026-10-11T00:45:00Z",
                "2026-10-11T00:50:00Z",
                "2026-10-11T00:55:00Z",
            ),
            Producer::Promotion => (40, "2026-10-11T01:11:00Z", PROMOTED, "2026-10-11T01:20:00Z"),
            _ => (30, START, UP, END),
        };
        let m = Manifest::parse(&serde_json::to_vec(&coordinates())?, TAG)?;
        let mut entries = Vec::new();
        for (name, value) in files {
            entries.push((name.to_owned(), serde_json::to_vec(&value)?));
        }
        let blob = zip(entries)?;
        let loc = json!({"run_id":run,"run_attempt":2,"job_id":id+1000,"artifact_id":id,"artifact_digest":sha(&blob)});
        let name = kind.artifact(&m, &serde_json::from_value(loc.clone())?);
        let repo = json!({"id":101,"full_name":PUBLIC});
        let workflow = json!({"id":run,"run_attempt":2,"repository":repo,"head_repository":repo,
            "head_sha":SHA,"head_branch":if run==30{TAG}else{"main"},
            "event":if run==30{"push"}else{"workflow_dispatch"},
            "path":format!(".github/workflows/{}",kind.workflow()),
            "status":"completed","conclusion":"success","created_at":start,"run_started_at":start,"updated_at":end});
        let root = format!("{RUNS}/{run}");
        let attempt = format!("{root}/attempts/2");
        self.json.insert(root.clone(), workflow.clone());
        self.json.insert(attempt.clone(), workflow);
        let (upload, needed) = kind.steps();
        let steps = std::iter::once(upload)
            .chain(needed.iter().copied())
            .enumerate()
            .map(|(i, step)| {
                json!({
                    "name":step,"number":i+1,"status":"completed","conclusion":"success"
                })
            })
            .collect::<Vec<_>>();
        let jobs = self
            .json
            .entry(format!("{attempt}/jobs?per_page=100"))
            .or_insert_with(|| json!({"jobs":[]}));
        let rows = jobs
            .get_mut("jobs")
            .and_then(Value::as_array_mut)
            .context("missing jobs")?;
        rows.push(json!({"name":kind.job(),"id":id+1000,"run_id":run,"run_attempt":2,"head_sha":SHA,
            "started_at":start,"completed_at":end,"status":"completed","conclusion":"success","steps":steps}));
        let count = rows.len();
        jobs.as_object_mut()
            .context("jobs object")?
            .insert("total_count".into(), json!(count));
        let reference = json!({"id":id,"name":name,"digest":sha(&blob),"created_at":uploaded});
        let item = extend(
            &reference,
            json!({"expired":false,"size_in_bytes":blob.len(),
            "workflow_run":{"id":run,"head_sha":SHA,"repository_id":101,"head_repository_id":101}}),
        )?;
        self.json.insert(
            format!("{root}/artifacts?name={name}&per_page=100"),
            json!({"total_count":1,"artifacts":[item]}),
        );
        if kind == Producer::Candidate {
            let log = format!(
                "{uploaded} Artifact {name} successfully finalized. Artifact ID {id}\n{uploaded} SHA256 digest of uploaded artifact is {}\n",
                digest_hex(&blob)
            );
            self.bytes.insert(
                format!("{attempt}/logs"),
                zip(vec![(
                    format!("{}/1_Upload.txt", kind.job()),
                    log.into_bytes(),
                )])?,
            );
        }
        self.bytes
            .insert(format!("{REPO}/actions/artifacts/{id}/zip"), blob);
        Ok((loc, reference))
    }
}

fn fixture() -> Result<(Mock, Value)> {
    fixture_with_promotion(|_| {})
}

fn fixture_with_promotion(mutate: impl FnOnce(&mut Value)) -> Result<(Mock, Value)> {
    let mut api = Mock::new();
    let hash = json!({"digest":HASH,"version":VERSION});
    let name = format!("container-candidate-{SHA}.json");
    let (candidate,_)=api.upload(Producer::Candidate,21,vec![(&name,json!({
        "schema":"tokmd.release-candidate/v1","source_commit":SHA,"version":VERSION,
        "candidate_ref":format!("{IMAGE}:candidate-{SHA}"),"digest":HASH,
        "platforms":["linux/amd64","linux/arm64"],"anonymous_pull":true,"version_smoke":true,
        "mounted_packet":{"schema":"tokmd.evidence-packet/v1","status":"complete","content":true}
    }))])?;
    let crates = members()
        .into_iter()
        .rev()
        .map(|n| {
            json!({"name":n,"version":VERSION,"state":"present",
        "dependencies_resolvable":true,"error":null})
        })
        .collect::<Vec<_>>();
    let inventory = json!({"schema_version":"tokmd.publish_registry.v1","workspace_version":VERSION,
        "status":"passed","dependency_check_scope":"workspace_internal_publish_edges","crates":crates,
        "generated_at":"2026-10-11T01:05:30.5Z"});
    let entries = members()
        .into_iter()
        .rev()
        .map(|n| {
            json!({"name":n,"version":VERSION,"state":"published",
        "dependency_closure":true,"registry_visible":true,"updated_at":"2026-10-11T01:04:00Z"})
        })
        .collect::<Vec<_>>();
    let publisher = json!({"schema":"tokmd.publish_receipt.v3","schema_version":3,"state":"complete",
        "identity":{"source_commit":SHA,"source_tree":TREE},"generation":6,"workspace_version":VERSION,
        "crates":entries,"publish_order":["tokmd-types","tokmd"]});
    let (pl, pref) = api.upload(
        Producer::Publisher,
        31,
        vec![
            ("workflow-identity.json", published()),
            ("publish-receipt.json", publisher),
            ("registry-inventory.json", inventory),
        ],
    )?;
    let (cl, cref) = api.upload(
        Producer::Consumer,
        32,
        vec![
            ("tokmd.release_consumer_smoke.v2.json", consumer()?),
            ("release-consumer-smoke.md", json!("summary")),
        ],
    )?;
    let finalization = extend(
        &published(),
        json!({"schema":"tokmd.release_finalization.v1","publisher":pref,"consumer":cref,
        "release_id":300,"assets":bundled_assets(),"container_digest":HASH,"latest":true,"status":"passed",
        "release_created":true,"assets_complete":true,"registry_complete":true,"consumer_verified":true}),
    )?;
    let (fl, fref) = api.upload(
        Producer::Finalization,
        33,
        vec![("tokmd.release_finalization.v1.json", finalization)],
    )?;
    let mut promotion = json!({"schema":"tokmd.release_alias_promotion.v2","stage":"complete","overall":"passed",
        "recovery":"none","tag":TAG,"repository":PUBLIC,"source_commit":SHA,"source_tree":TREE,
        "workflow_source":SHA,"promotion_run":"40","promotion_attempt":"2","run_id":"30","run_attempt":"2",
        "image":IMAGE,"expected_digest":HASH,"create_minor":false,"v1_before":SHA,
        "verified":{"1":hash,"1.15":hash,"latest":hash,"v1":SHA},"before":{"1":hash,"1.15":hash,"latest":hash},
        "inventory_observed_at":"2026-10-11T01:11:00Z","observed_at":"2026-10-11T01:11:59.123456+00:00","release_id":300,"finalization":fref,"attempted":[]});
    mutate(&mut promotion);
    let (promo, _) = api.upload(
        Producer::Promotion,
        41,
        vec![("release-alias-promotion.json", promotion)],
    )?;
    Ok((
        api,
        extend(
            &coordinates(),
            json!({"candidate":candidate,
        "release":{"run_id":30,"run_attempt":2,"publisher":pl,"consumer":cl,"finalization":fl},"promotion":promo}),
        )?,
    ))
}

fn inspect_fixture(api: &Mock, coords: &Value) -> Result<Receipt> {
    let m = Manifest::parse(&serde_json::to_vec(coords)?, TAG)?;
    let mut receipt: Receipt = serde_json::from_slice(include_bytes!(
        "../../../../tests/fixtures/release-status-complete.json"
    ))?;
    prepare(&mut receipt);
    receipt.publication = not_run_publication("fixture");
    for fact in [
        &mut receipt.github_release,
        &mut receipt.assets,
        &mut receipt.consumer_proof,
        &mut receipt.registry,
        &mut receipt.ghcr_exact,
        &mut receipt.ghcr_aliases,
        &mut receipt.action_alias,
        &mut receipt.action_exact,
        &mut receipt.nix,
        &mut receipt.wasm,
        &mut receipt.finalization,
    ] {
        *fact = not_run("fixture");
    }
    observe(api, &m, &members(), &mut receipt);
    ensure!(!receipt.authenticated && !receipt.complete);
    Ok(receipt)
}

#[test]
fn full_chain_derives_readiness_but_simulated_transport_never_authenticates() -> Result<()> {
    let (api, coords) = fixture()?;
    let r = inspect_fixture(&api, &coords)?;
    ensure!(ready(&r), "{r:?}");
    ensure!(!super::super::is_complete(&r));
    ensure!(serde_json::from_value::<Receipt>(serde_json::to_value(&r)?).is_err());
    Ok(())
}

#[test]
fn release_copy_must_reach_the_tag_and_both_latest_reads() -> Result<()> {
    let tag = format!("{REPO}/releases/tags/{TAG}");
    let latest = format!("{REPO}/releases/latest");
    let (mut api, coords) = fixture()?;
    for path in [&tag, &latest] {
        let baseline = api.json(path)?;
        for value in [
            None,
            Some(json!(null)),
            Some(json!("")),
            Some(json!("# tokmd 1.15.0\n\nReviewed notes.")),
            Some(json!(format!("    {BODY}"))),
            Some(json!(format!("{BODY}extra text"))),
            Some(json!(format!("{BODY}\n## generated elsewhere"))),
        ] {
            let mut changed = baseline.clone();
            let fields = changed.as_object_mut().context("fixture Release")?;
            fields.remove("body");
            if let Some(value) = value {
                fields.insert("body".into(), value);
            }
            api.json.insert(path.clone(), changed);
            ensure!(!ready(&inspect_fixture(&api, &coords)?), "{path}");
        }
        api.json.insert(path.clone(), baseline);
    }
    // Accept a generated appendix and transport line endings when both
    // endpoints still carry the same copy.
    for tail in ["", "\n## Generated\n\n* Reviewed change"] {
        let served = format!("{BODY}{tail}");
        for (path, text) in [
            (&tag, served.replace('\n', "\r\n")),
            (&latest, served.trim_end_matches('\n').to_owned()),
        ] {
            let fields = api.json.get_mut(path).context("fixture Release")?;
            *fields.get_mut("body").context("fixture body")? = json!(text);
        }
        ensure!(ready(&inspect_fixture(&api, &coords)?));
    }
    Ok(())
}

#[test]
fn identical_stale_copy_and_late_edits_cannot_establish_readiness() -> Result<()> {
    let tag = format!("{REPO}/releases/tags/{TAG}");
    let latest = format!("{REPO}/releases/latest");
    for stale in [
        "# tokmd 1.15.0\n\nReviewed notes.",
        "    # tokmd 1.15.1\n\nReviewed notes.",
        "# tokmd 1.15.1\n\nReviewed notes.\nnot a separate appendix",
    ] {
        let (mut api, coords) = fixture()?;
        for path in [&tag, &latest] {
            let response = api.json.get_mut(path).context("fixture Release")?;
            *response.get_mut("body").context("fixture body")? = json!(stale);
        }
        let receipt = inspect_fixture(&api, &coords)?;
        ensure!(receipt.github_release.state == State::Failed && !ready(&receipt));
        ensure!(receipt.assets.state == State::Passed);
        ensure!(receipt.consumer_proof.state == State::Passed);
        ensure!(receipt.finalization.state == State::NotRun);
    }
    // The first latest check matches the tag. A change to just the generated
    // appendix during alias inspection must invalidate the prior observation.
    let (mut api, coords) = fixture()?;
    api.first_latest.set(Some(api.json(&latest)?));
    let response = api.json.get_mut(&latest).context("fixture Release")?;
    *response.get_mut("body").context("fixture body")? =
        json!(format!("{BODY}\nReplacement appendix"));
    let receipt = inspect_fixture(&api, &coords)?;
    ensure!(receipt.finalization.state == State::Unavailable && !ready(&receipt));
    Ok(())
}

#[test]
fn unverified_copy_keeps_release_unrun_and_assets_observable() -> Result<()> {
    let tag = format!("{REPO}/releases/tags/{TAG}");
    for state in [State::Missing, State::Unavailable, State::Failed] {
        for served in [json!(null), json!("stale"), json!(BODY)] {
            let (mut api, mut coords) = fixture()?;
            if state == State::Missing {
                coords
                    .as_object_mut()
                    .context("manifest")?
                    .remove("preflight");
            } else {
                api.preflight = state;
            }
            let response = api.json.get_mut(&tag).context("fixture Release")?;
            *response.get_mut("body").context("fixture body")? = served;
            let r = inspect_fixture(&api, &coords)?;
            ensure!(r.preflight.as_ref().is_some_and(|p| p.state == state));
            ensure!(r.github_release.state == State::NotRun);
            ensure!(r.assets.state == State::Passed && r.consumer_proof.state == State::Passed);
            ensure!(r.finalization.state == State::NotRun && !ready(&r));
        }
    }
    Ok(())
}

#[test]
fn missing_optional_coordinates_are_typed_not_passing() -> Result<()> {
    for key in ["preflight", "candidate", "release", "promotion"] {
        let (api, mut m) = fixture()?;
        m.as_object_mut().context("manifest")?.remove(key);
        let r = inspect_fixture(&api, &m)?;
        let status = match key {
            "preflight" => r.preflight.as_ref().context("preflight")?.state,
            "candidate" => r.candidate.as_ref().context("candidate")?.state,
            "release" => r.registry.state,
            _ => r.action_alias.state,
        };
        ensure!(!ready(&r) && status == State::Missing, "{key}");
    }
    Ok(())
}

#[test]
fn stale_foreign_planned_and_operator_verdicts_fail_closed() -> Result<()> {
    let (api, m) = fixture()?;
    for (path, value) in [
        ("/tag", json!("v1.15.2")),
        ("/source_sha", json!(BASE)),
        ("/schema", json!("tokmd.release_status.v2")),
        ("/repository", json!(SWARM)),
        ("/preflight/repository", json!(SWARM)),
        ("/preflight/affected_base_sha", json!(TREE)),
        ("/release/consumer/run_attempt", json!(1)),
        ("/promotion/artifact_id", json!(31)),
        ("/release/publisher/artifact_digest", json!("sha256:0")),
        ("/candidate/run_id", json!(30)),
    ] {
        let mut other = m.clone();
        *other.pointer_mut(path).context("fixture pointer")? = value;
        ensure!(inspect_fixture(&api, &other).is_err(), "{path}");
    }
    ensure!(
        inspect_fixture(
            &api,
            &extend(&m, json!({"authenticated":true,"complete":true}))?
        )
        .is_err()
    );
    ensure!(unique::parse(br#"{"entry":{"status":"failed","status":"passed"}}"#).is_err());
    Ok(())
}

#[test]
fn every_observed_surface_fails_closed_on_an_identity_or_readback_change() -> Result<()> {
    for alias in [TAG, "v1", "1", "1.15", "latest", VERSION] {
        let (mut api, m) = fixture()?;
        api.moved = Some(alias);
        ensure!(!ready(&inspect_fixture(&api, &m)?), "{alias}");
    }
    for state in [
        State::Missing,
        State::Pending,
        State::Unavailable,
        State::Failed,
        State::NotSupported,
        State::NotRun,
        State::PolicyInapplicable,
    ] {
        let (mut api, m) = fixture()?;
        api.preflight = state;
        let result = inspect_fixture(&api, &m)?;
        ensure!(result.preflight.as_ref().is_some_and(|p| p.state == state) && !ready(&result));
    }
    let (mut api, m) = fixture()?;
    api.registry = false;
    let result = inspect_fixture(&api, &m)?;
    ensure!(result.registry.state == State::Failed && !ready(&result));
    Ok(())
}

#[test]
fn producer_attempt_artifact_and_graph_cannot_be_substituted() -> Result<()> {
    for (path, key, change) in [
        (
            format!("{RUNS}/30/attempts/2"),
            "/event",
            json!("pull_request"),
        ),
        (format!("{RUNS}/20/attempts/2"), "/head_sha", json!(BASE)),
        (
            format!("{RUNS}/40/attempts/2"),
            "/repository/full_name",
            json!(SWARM),
        ),
        (format!("{RUNS}/30"), "/run_attempt", json!(3)),
        (
            format!("{RUNS}/30/attempts/2/jobs?per_page=100"),
            "/jobs/1/steps/1/conclusion",
            json!("skipped"),
        ),
        (
            format!("{RUNS}/30/attempts/2/jobs?per_page=100"),
            "/total_count",
            json!(4),
        ),
        (
            format!("{RUNS}/30/artifacts?name=release-publish-{SHA}-2&per_page=100"),
            "/artifacts/0/expired",
            json!(true),
        ),
        (
            format!("{RUNS}/30/artifacts?name=consumer-smoke-final-{SHA}-2&per_page=100"),
            "/artifacts/0/workflow_run/head_repository_id",
            json!(666),
        ),
        (
            format!("{RUNS}/30/artifacts?name=consumer-smoke-final-{SHA}-2&per_page=100"),
            "/artifacts/0/created_at",
            json!("2026-10-10T01:00:00Z"),
        ),
        (
            format!("{REPO}/git/commits/{SHA}"),
            "/parents/1/sha",
            json!(BASE),
        ),
        (
            format!("{REPO}/git/commits/{SWARM_HEAD}"),
            "/tree/sha",
            json!(BASE),
        ),
        (
            format!("repos/{SWARM}/branches/main"),
            "/protected",
            json!(false),
        ),
        (
            format!("{REPO}/releases/tags/{TAG}"),
            "/assets/0/digest",
            json!(HASH),
        ),
        (format!("{REPO}/releases/latest"), "/id", json!(22)),
    ] {
        let (mut api, m) = fixture()?;
        *api.json
            .get_mut(&path)
            .and_then(|v| v.pointer_mut(key))
            .context("producer fixture")? = change;
        ensure!(!ready(&inspect_fixture(&api, &m)?), "{path} {key}");
    }
    let (mut api, m) = fixture()?;
    api.bytes.remove(&format!("{RUNS}/20/attempts/2/logs"));
    ensure!(!ready(&inspect_fixture(&api, &m)?));
    for id in [21, 31, 32, 33, 41] {
        let (mut api, m) = fixture()?;
        let data = api
            .bytes
            .get_mut(&format!("{REPO}/actions/artifacts/{id}/zip"))
            .context("producer download")?;
        *data.first_mut().context("nonempty ZIP")? = 0;
        ensure!(!ready(&inspect_fixture(&api, &m)?));
    }
    Ok(())
}

#[test]
fn altered_or_unobserved_consumer_and_publisher_entries_cannot_pass() -> Result<()> {
    let (api, coords) = fixture()?;
    let m = Manifest::parse(&serde_json::to_vec(&coords)?, TAG)?;
    let release = m.release.as_ref().context("release")?;
    let index = receipts::assets(&api.json(&format!("{REPO}/releases/latest"))?, &m)?;
    for (pointer, value) in [
        ("/overall", json!("partial")),
        ("/schema", json!("tokmd.release_consumer_smoke.v1")),
        ("/entries/0/status", json!("planned")),
        ("/entries/0/release_kind", json!("rc")),
        ("/entries/1/surface", json!("binary-linux-amd64")),
        ("/entries/2/run_id", json!("22")),
        ("/entries/3/observed_version", json!("tokmd 1.14.0")),
        ("/entries/4/sha256", json!("a".repeat(64))),
        ("/entries/5/attestations", json!("skipped")),
        ("/entries/6/digest", json!("sha256:wrong")),
        ("/entries/7/packet_status", json!("failed")),
        ("/entries/8/status", json!("not_supported")),
        ("/entries/9/status", json!("policy_inapplicable")),
        ("/entries", json!([])),
    ] {
        let mut b = hosted::artifact(
            &api,
            &m,
            release.consumer.as_ref().context("consumer")?,
            Producer::Consumer,
        )?;
        let entry = b
            .files
            .get_mut("tokmd.release_consumer_smoke.v2.json")
            .context("consumer entry")?;
        *entry.pointer_mut(pointer).context("entry path")? = value;
        ensure!(
            receipts::consumers(&m, release, &b, &index, HASH).is_err(),
            "{pointer}"
        );
    }
    for (file, path, value) in [
        ("workflow-identity.json", "/source_tree", json!(BASE)),
        (
            "registry-inventory.json",
            "/crates/1/state",
            json!("yanked"),
        ),
        (
            "registry-inventory.json",
            "/crates/1/dependencies_resolvable",
            json!(false),
        ),
        (
            "registry-inventory.json",
            "/crates/1/name",
            json!("tokmd-types"),
        ),
        (
            "publish-receipt.json",
            "/publish_order",
            json!(["tokmd", "tokmd-types"]),
        ),
        ("registry-inventory.json", "/crates", json!([])),
        (
            "registry-inventory.json",
            "/generated_at",
            json!("2026-10-01T01:04:00Z"),
        ),
        (
            "publish-receipt.json",
            "/crates/0/updated_at",
            json!("2026-10-12T01:04:00Z"),
        ),
    ] {
        let mut b = hosted::artifact(
            &api,
            &m,
            release.publisher.as_ref().context("publisher")?,
            Producer::Publisher,
        )?;
        *b.files
            .get_mut(file)
            .and_then(|x| x.pointer_mut(path))
            .context("publisher entry")? = value;
        ensure!(
            receipts::publisher(&m, release, &b, &members()).is_err(),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn image_needs_raw_digest_and_both_platforms() -> Result<()> {
    let linux = |arch: &str| json!({"platform":{"os":"linux","architecture":arch},"digest":HASH});
    let doc = |names: &[&str]| {
        serde_json::to_vec(
            &json!({"schemaVersion":2,"manifests":names.iter().map(|a|linux(a)).collect::<Vec<_>>()}),
        )
    };
    let index = doc(&["amd64", "arm64"])?;
    hosted::image(&index, &sha(&index))?;
    ensure!(hosted::image(&index, HASH).is_err());
    for names in [vec!["arm64"], vec!["amd64", "arm64", "amd64"]] {
        let other = doc(&names)?;
        ensure!(hosted::image(&other, &sha(&other)).is_err());
    }
    Ok(())
}

#[test]
fn live_schema_is_distinct_from_untrusted_v2_and_requires_all_terminal_facts() -> Result<()> {
    let schema: Value = serde_json::from_str(include_str!(
        "../../../../../docs/release-status-components.schema.json"
    ))?;
    let validator = jsonschema::validator_for(&schema)?;
    let (api, coords) = fixture()?;
    let mut r = inspect_fixture(&api, &coords)?;
    if let Some(p) = r.preflight.as_mut() {
        p.evidence = Some("simulated receipt".into());
    }
    let fixture = serde_json::to_value(&r)?;
    ensure!(
        validator.is_valid(&fixture),
        "{}",
        validator
            .iter_errors(&fixture)
            .map(|err| err.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let declared = extend(&fixture, json!({"authenticated":true,"complete":true}))?;
    ensure!(validator.is_valid(&declared));
    ensure!(serde_json::from_value::<Receipt>(declared.clone()).is_err());
    for key in [
        "publication",
        "preflight",
        "candidate",
        "registry",
        "finalization",
        "ghcr_aliases",
        "action_alias",
        "consumer_proof",
    ] {
        let mut altered = declared.clone();
        *altered
            .pointer_mut(&format!("/{key}/state"))
            .context("state")? = json!("missing");
        ensure!(!validator.is_valid(&altered), "{key}");
    }
    Ok(())
}

#[test]
fn retry_cannot_move_the_pre_tag_evidence_deadline() -> Result<()> {
    for (triggered, expected) in [
        ("2026-10-11T00:54:59Z", false),
        ("2026-10-11T00:55:00Z", false),
        ("2026-10-11T00:55:01Z", true),
        ("2026-10-11T01:00:01Z", false),
    ] {
        let (mut api, coords) = fixture()?;
        let root = api.json.get_mut(&format!("{RUNS}/30")).context("release")?;
        *root.get_mut("created_at").context("created")? = json!(triggered);
        *root.get_mut("updated_at").context("updated")? = json!("2026-12-01T01:01:10Z");
        ensure!(
            ready(&inspect_fixture(&api, &coords)?) == expected,
            "original push {triggered}"
        );
    }
    for end in [None, Some(START), Some("2026-10-11T01:01:00Z")] {
        let (mut api, coords) = fixture()?;
        api.preflight_end = end;
        ensure!(!ready(&inspect_fixture(&api, &coords)?));
    }
    Ok(())
}

#[test]
fn promotion_requires_a_terminal_observation_in_the_upload_window() -> Result<()> {
    for change in [
        json!({"reason":"still recovering"}),
        json!({"observed_at":null}),
        json!({"observed_at":"2026-10-11T01:10:59+00:00"}),
        json!({"observed_at":"2026-10-11T01:12:01+00:00"}),
        json!({"observed_at":"2026-10-11T02:11:30+01:00"}),
    ] {
        let (api, coords) = fixture_with_promotion(|value| {
            if let (Some(row), Some(change)) = (value.as_object_mut(), change.as_object()) {
                row.extend(change.clone());
            }
        })?;
        ensure!(!ready(&inspect_fixture(&api, &coords)?));
    }
    Ok(())
}

#[test]
fn current_registry_read_requires_one_matching_unyanked_version() -> Result<()> {
    let name = "tokmd";
    let item = json!({"crate":name,"num":VERSION,"yanked":false});
    let doc = json!({"crate":{"id":name,"name":name},"versions":[item]});
    let visible =
        |value: &Value| hosted::version_visible(&serde_json::to_vec(value)?, name, VERSION);
    ensure!(visible(&doc)?);
    for (path, bad) in [
        ("/crate/id", json!("other")),
        ("/crate/name", json!("other")),
        ("/versions/0/num", json!("1.15.0")),
        ("/versions/0/crate", json!("other")),
        ("/versions/0/yanked", json!(true)),
        ("/versions/0/yanked", Value::Null),
        ("/versions", json!([item, item])),
        ("/versions", json!([])),
    ] {
        let mut v = doc.clone();
        *v.pointer_mut(path).context("registry pointer")? = bad;
        ensure!(!matches!(visible(&v), Ok(true)), "{path}");
    }
    ensure!(hosted::version_visible(br#"{"crate":{"id":"foreign","id":"tokmd","name":"tokmd"},"versions":[{"crate":"tokmd","num":"1.15.1","yanked":false}]}"#,name,VERSION).is_err());
    Ok(())
}

#[test]
fn only_public_pull_lookups_and_unambiguous_raw_images() -> Result<()> {
    let header = hosted::public_header(b"{\"token\":\"synthetic-a.B/2+==\"}\n200")?;
    ensure!(header == b"Authorization: Bearer synthetic-a.B/2+==\n");
    for reply in [
        "{\"token\":\"synthetic\"}\n302",
        "{\"token\":\"a\",\"token\":\"b\"}\n200",
        "{\"token\":\"\"}\n200",
        "{\"token\":\"line\\r\\nsecond\"}\n200",
        "{\"access_token\":\"foreign\"}\n200",
    ] {
        ensure!(hosted::public_header(reply.as_bytes()).is_err());
    }
    for invalid in [
        "",
        ".",
        "1.",
        "../latest",
        "2/foo",
        "1.15.0?other",
        "1.15.0#latest",
        "candidate-0123",
    ] {
        ensure!(hosted::image_request(invalid).is_err());
    }
    for tag in [VERSION, "1.15", "1", "latest"] {
        let command = hosted::image_request(tag)?;
        let args = command
            .get_args()
            .filter_map(|s| s.to_str())
            .collect::<Vec<_>>();
        ensure!(args.first() == Some(&"--disable") && args.ends_with(&["--header", "@-"]));
        ensure!(
            args.iter().any(
                |s| *s == format!("https://ghcr.io/v2/effortlessmetrics/tokmd/manifests/{tag}")
            )
        );
        ensure!(
            !args
                .iter()
                .any(|s| s.contains("Bearer") || s.contains("synthetic") || s.contains("location"))
        );
    }
    let row = |arch: &str| json!({"digest":HASH,"platform":{"architecture":arch,"os":"linux"}});
    let index = json!({"schemaVersion":2,"manifests":[row("amd64"),row("arm64")]}).to_string();
    let expected = sha(index.as_bytes());
    let wrap = |header: &str, body: &str, status: &str| {
        format!("HTTP/2 200\r\n{header}\r\n\r\n{body}\n{status}")
    };
    let valid = format!("docker-content-digest: {expected}");
    hosted::image_response(wrap(&valid, &index, "200").as_bytes(), &expected)?;
    for bad in [
        wrap(&valid, &index, "301"),
        wrap("", &index, "200"),
        wrap(&format!("{valid}\r\n{valid}"), &index, "200"),
        wrap(&format!("Docker-Content-Digest: {HASH}"), &index, "200"),
        wrap(&valid, &format!("{index}\n"), "200"),
    ] {
        ensure!(hosted::image_response(bad.as_bytes(), &expected).is_err());
    }
    Ok(())
}

#[test]
fn catalog_preserves_publication_order_rate_and_message_boundaries() -> Result<()> {
    let names = members();
    let command = hosted::catalog_request(&names)?;
    let args = command
        .get_args()
        .filter_map(|s| s.to_str())
        .collect::<Vec<_>>();
    ensure!(args.first() == Some(&"--disable") && args.windows(2).any(|w| w == ["--rate", "1/s"]));
    ensure!(!args.contains(&"--parallel") && args.contains(&"--fail-early"));
    let urls = args
        .iter()
        .filter(|x| x.starts_with("https://"))
        .copied()
        .collect::<Vec<_>>();
    ensure!(
        urls == [
            "https://crates.io/api/v1/crates/tokmd",
            "https://crates.io/api/v1/crates/tokmd-types"
        ]
    );
    for bad in [vec![], vec!["tokmd?other".into()], vec!["../tokmd".into()]] {
        ensure!(hosted::catalog_request(&bad).is_err());
    }
    let row = |name: &str| {
        format!(
            "{}\x1e200\x1e",
            json!({"crate":{"name":name,"id":name},"versions":[{"num":VERSION,"crate":name,"yanked":false}]})
        )
    };
    let a = row("tokmd");
    let b = row("tokmd-types");
    let complete = format!("{a}{b}");
    let check = |data: &str| hosted::catalog_visible(data.as_bytes(), &names, VERSION);
    ensure!(check(&complete)?);
    for bad in [
        String::new(),
        a.clone(),
        format!("{b}{a}"),
        format!("{a}{a}"),
        format!("{a}{b}{a}"),
        complete.replace("\x1e200", "\x1e301"),
        complete.replace("\x1e200", "\x1e429"),
        complete.trim_end_matches('\x1e').to_string(),
        complete.replace("false", "true"),
        complete.replace("tokmd-types", "foreign"),
        complete.replace("\x1e200\x1e", ""),
    ] {
        ensure!(!matches!(check(&bad), Ok(true)));
    }
    Ok(())
}
