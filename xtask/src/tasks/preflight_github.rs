//! Read-only GitHub.com transport for the release preflight verifier.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

const JSON_LIMIT: usize = 4 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const INSPECTION_TIMEOUT: Duration = Duration::from_secs(180);

pub(in crate::tasks::release_status) struct Client {
    deadline: Instant,
}

impl Client {
    pub(in crate::tasks::release_status) fn new() -> Self {
        Self {
            deadline: Instant::now() + INSPECTION_TIMEOUT,
        }
    }

    pub(in crate::tasks::release_status) fn json(&self, endpoint: &str) -> Result<Value> {
        let body = self.get(endpoint, JSON_LIMIT, "application/vnd.github+json")?;
        serde_json::from_slice(&body).context("invalid GitHub JSON response")
    }

    pub(in crate::tasks::release_status) fn bytes(
        &self,
        endpoint: &str,
        max: usize,
    ) -> Result<Vec<u8>> {
        self.get(endpoint, max, "application/vnd.github+json")
    }

    pub(in crate::tasks::release_status) fn raw_file(
        &self,
        endpoint: &str,
        max: usize,
    ) -> Result<Vec<u8>> {
        self.get(endpoint, max, "application/vnd.github.raw+json")
    }

    fn get(&self, endpoint: &str, max: usize, accept: &str) -> Result<Vec<u8>> {
        ensure!(
            (endpoint.starts_with("repos/EffortlessMetrics/tokmd-swarm/")
                || endpoint.starts_with("repos/EffortlessMetrics/tokmd/"))
                && !endpoint.contains(['\\', '{', '}'])
                && !endpoint.split('/').any(|part| matches!(part, "." | ".."))
                && endpoint.is_ascii()
                && !endpoint.bytes().any(|byte| byte.is_ascii_control()),
            "invalid preflight GitHub endpoint"
        );
        let now = Instant::now();
        ensure!(now < self.deadline, "GitHub preflight inspection timed out");
        let deadline = self.deadline.min(now + REQUEST_TIMEOUT);
        let mut command = Command::new("gh");
        command
            .args([
                "api",
                "--hostname",
                "github.com",
                "--method",
                "GET",
                "--header",
            ])
            .arg(format!("Accept: {accept}"))
            .arg(endpoint)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env_remove("GH_FORCE_TTY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command_output(command, max, deadline, None)
    }

    /// Resolve the actual tag reference, peeling each annotated tag to its
    /// target. A caller-provided commit or a same-named branch cannot stand in
    /// for the tag on the inspected repository.
    pub(in crate::tasks::release_status) fn check_tag(
        &self,
        repository: &str,
        tag: &str,
        source_sha: &str,
    ) -> Result<()> {
        let encoded = encode_ref_component(tag);
        let reference = self.json(&format!("repos/{repository}/git/ref/tags/{encoded}"))?;
        ensure!(
            reference.get("ref").and_then(Value::as_str) == Some(&format!("refs/tags/{tag}")),
            "GitHub returned a different tag reference"
        );
        let mut response = reference;
        for _ in 0..16 {
            let kind = response.pointer("/object/type").and_then(Value::as_str);
            let sha = response
                .pointer("/object/sha")
                .and_then(Value::as_str)
                .context("GitHub tag target lacks an object SHA")?;
            ensure!(
                matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "invalid GitHub tag target SHA"
            );
            match kind {
                Some("commit") => {
                    ensure!(
                        sha.eq_ignore_ascii_case(source_sha),
                        "hosted tag commit differs from the verified source"
                    );
                    return Ok(());
                }
                Some("tag") => {
                    let object = self.json(&format!("repos/{repository}/git/tags/{sha}"))?;
                    ensure!(
                        object
                            .get("sha")
                            .and_then(Value::as_str)
                            .is_some_and(|value| value.eq_ignore_ascii_case(sha)),
                        "hosted annotated tag object identity differs from its reference"
                    );
                    response = object;
                }
                _ => bail!("unsupported GitHub tag target"),
            }
        }
        bail!("hosted annotated tag chain exceeds the inspection limit")
    }
}

fn encode_ref_component(reference: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in reference.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            // Formatting into a String is infallible.
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

// One process reads the complete ordered catalog with at most one
// transfer start per second. Ordinary provider reads keep their deadlines.
pub(in crate::tasks::release_status) fn bounded_catalog(
    command: Command,
    max: usize,
) -> Result<Vec<u8>> {
    command_output(command, max, Instant::now() + Duration::from_secs(60), None)
}

pub(in crate::tasks::release_status) fn bounded_read(
    command: Command,
    max: usize,
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    command_output(command, max, Instant::now() + REQUEST_TIMEOUT, input)
}

fn command_output(
    mut command: Command,
    max: usize,
    deadline: Instant,
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().context("start read-only client")?;
    let result = (|| {
        let stdout = child
            .stdout
            .take()
            .context("open read-only client output")?;
        let stdin = child.stdin.take();
        let (sender, receiver) = mpsc::sync_channel(1);
        thread::Builder::new()
            .spawn(move || {
                if let Some(data) = input {
                    let Some(mut stdin) = stdin else { return };
                    if stdin.write_all(&data).is_err() {
                        return;
                    }
                }
                let mut bytes = Vec::new();
                let read = stdout
                    .take((max as u64).saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map(|_| bytes);
                let _ = sender.send(read);
            })
            .context("start client response reader")?;
        let bytes = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("client response timed out or closed")?
            .context("read client response")?;
        ensure!(
            bytes.len() <= max,
            "client response exceeded its byte limit"
        );
        loop {
            if let Some(status) = child.try_wait().context("wait for read-only client")? {
                ensure!(status.success(), "client request failed with {status}");
                return Ok(bytes);
            }
            ensure!(Instant::now() < deadline, "client request timed out");
            thread::sleep(Duration::from_millis(10));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
