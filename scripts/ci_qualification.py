"""Explicit qualification admission using native context and Git source refs.

This script never dispatches a run, changes a status, cancels work, or uses a
credential. GitHub supplies the event/context; git reads only public source refs.
The required Rust job repeats native-event and source validation before and after proof.
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from ci_budget import run_command


SHA = re.compile(r"[0-9a-f]{40}\Z")
REPOSITORY = "EffortlessMetrics/tokmd-swarm"
SHARED_REPOSITORIES = frozenset((REPOSITORY, "EffortlessMetrics/tokmd"))


def native_repository(value):
    if not isinstance(value, str) or value not in SHARED_REPOSITORIES:
        raise ValueError("native run repository must be a supported shared-workflow repository")
    return value


def match_event_repository(event, repository):
    if event.get("repository", {}).get("full_name") != repository:
        raise ValueError("native event repository differs from the native run repository")


def request_inputs(event, context):
    if context["event_name"] == "workflow_dispatch":
        return event.get("inputs", {}), None
    if context["event_name"] != "pull_request" or event.get("action") != "labeled" or event.get("label", {}).get("name") != "ci:qualify":
        raise ValueError("explicit qualification request required")
    pr = event.get("pull_request", {})
    if pr.get("state") != "open" or pr.get("base", {}).get("ref") != "main":
        raise ValueError("qualification requires an open PR targeting main")
    body = pr.get("body") or ""
    manifests = re.findall(r"<!-- tokmd-qualification:v1\s*\n(.*?)\n-->", body, re.DOTALL)
    if len(manifests) != 1:
        raise ValueError("one exact qualification request manifest is required")
    request = json.loads(manifests[0])
    if not isinstance(request, dict):
        raise ValueError("qualification request must be a JSON object")
    return request, pr


def admit(event, context, read_refs):
    repository = native_repository(context["repository"])
    if context["event_name"] == "push" and context["ref"] == "refs/heads/main":
        match_event_repository(event, repository)
        return {"mode": "main-push", "head": context["sha"], "base": "", "pr": ""}
    inputs, native_pr = request_inputs(event, context)
    if not isinstance(inputs, dict):
        raise ValueError("qualification inputs must be an object")
    pr = inputs.get("pull_request", "")
    head, base = inputs.get("head_sha", ""), inputs.get("base_sha", "")
    if not isinstance(pr, str) or not re.fullmatch(r"[1-9][0-9]*", pr):
        raise ValueError("pull_request must be a positive integer")
    if not isinstance(head, str) or not isinstance(base, str) or not SHA.fullmatch(head) or not SHA.fullmatch(base):
        raise ValueError("head_sha and base_sha must be full lowercase commit SHAs")
    if inputs.get("generation") != f"{head}:{base}":
        raise ValueError("generation must equal head_sha:base_sha")
    if inputs.get("expected_green") != "true":
        raise ValueError("request must explicitly assert expected-green local source and review")
    if native_pr is None:
        if context["sha"] != head or context["workflow_sha"] != head:
            raise ValueError("native run and workflow source must both equal the requested head")
        proof_sha = None
    else:
        match_event_repository(event, repository)
        if native_pr.get("base", {}).get("repo", {}).get("full_name") != repository:
            raise ValueError("native PR base repository differs from the native run repository")
        proof_sha = inputs.get("merge_sha", "")
        if not isinstance(proof_sha, str) or not SHA.fullmatch(proof_sha):
            raise ValueError("merge_sha must be the full exact composition commit")
        if (str(event.get("number")) != pr or native_pr.get("head", {}).get("sha") != head
                or native_pr.get("base", {}).get("sha") != base
                or context["sha"] != proof_sha or context["workflow_sha"] != proof_sha):
            raise ValueError("native PR source or merge composition differs from the request")
    decision = {"mode": "qualification" if native_pr is None else "pr-qualification", "head": head, "base": base, "pr": pr}
    if native_pr is not None:
        deadline = inputs.get("deadline_epoch", "")
        if not isinstance(deadline, str) or not deadline.isdecimal() or not 0 < int(deadline) - time.time() <= 20 * 60:
            raise ValueError("request deadline is missing, expired or exceeds 20 minutes")
        decision["deadline_epoch"] = deadline
    refs = read_refs(pr)
    if refs.get(f"refs/pull/{pr}/head") != head or refs.get("refs/heads/main") != base:
        raise ValueError("requested head or base is stale")
    if proof_sha is not None and refs.get(f"refs/pull/{pr}/merge") != proof_sha:
        raise ValueError("requested merge composition is stale")
    return decision


def live_refs(pr, request_deadline="", repository=REPOSITORY, initial_offset_ns=None):
    repository = native_repository(repository)
    start_ns = time.monotonic_ns()
    # A clock adjustment during event parsing may shorten the read, never extend it.
    offset_ns = start_ns - time.time_ns()
    if initial_offset_ns is not None:
        offset_ns = min(offset_ns, initial_offset_ns)
    endpoint_ns = start_ns + 20_000_000_000
    for deadline in (request_deadline, os.environ.get('QUALIFICATION_DEADLINE', '')):
        if deadline:
            endpoint_ns = min(endpoint_ns, int(deadline) * 1_000_000_000 + offset_ns)
    anchor = os.environ.get('CI_BUDGET_MONO_NS')
    if anchor:
        endpoint_ns = min(endpoint_ns, int(anchor))
    timeout = (endpoint_ns - time.monotonic_ns()) / 1e9
    if timeout <= 0:
        raise ValueError('source budget exhausted before source read')
    command = ["git", "ls-remote", f"https://github.com/{repository}.git", f"refs/pull/{pr}/head", f"refs/pull/{pr}/merge", "refs/heads/main"]
    if not sys.platform.startswith('linux'):
        # The owned-group observer is verified on Linux. Other platforms use
        # the portable child timeout without attempting unsupported signals.
        result = subprocess.run(command, check=True, text=True, capture_output=True, timeout=timeout)
        output = result.stdout
    else:
        with tempfile.TemporaryDirectory(prefix='tokmd-source-read-') as directory:
            root = Path(directory)
            with (root / 'stdout').open('w') as out, (root / 'stderr').open('w') as err:
                status = run_command(command, root / 'exit', grace=min(.1, timeout / 4), reserve=0,
                    deadline_mono_ns=endpoint_ns, stdout=out, stderr=err)
            output, error = (root / 'stdout').read_text(), (root / 'stderr').read_text()
            if status:
                raise subprocess.CalledProcessError(status, command, output, error)
    return {ref: sha for sha, ref in (line.split() for line in output.splitlines())}


def main():
    # Anchor the wall deadline before reading the event or querying Git.
    # Revalidation may have an earlier job-local limit from a prior step.
    initial_offset_ns = time.monotonic_ns() - time.time_ns()
    try:
        with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as stream:
            event = json.load(stream)
        context = {key: os.environ[env] for key, env in (
            ("event_name", "GITHUB_EVENT_NAME"), ("ref", "GITHUB_REF"),
            ("sha", "GITHUB_SHA"), ("workflow_sha", "GITHUB_WORKFLOW_SHA"),
            ("repository", "GITHUB_REPOSITORY"),
        )}
        def read_refs(pr):
            request, _ = request_inputs(event, context)
            return live_refs(pr, request.get('deadline_epoch', ''), context['repository'], initial_offset_ns)
        decision = admit(event, context, read_refs)
        inherited_anchor = os.environ.get("CI_BUDGET_MONO_NS")
        inherited_ns = int(inherited_anchor) if inherited_anchor else None
    except (KeyError, ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"qualification refused: {error}", file=sys.stderr)
        return 1
    # One deadline includes admission, routing, checkout/cache and all core commands.
    # Reserve one minute for TERM/KILL, receipts and native teardown. This does not
    # establish a platform queue bound or successful completion under 20 minutes.
    if decision["mode"] == "qualification":
        print("qualification refused: dispatch lacks the native PR context required by the current risk/proof lanes; migration is not qualified", file=sys.stderr)
        return 1
    local_deadline = os.environ.get("QUALIFICATION_DEADLINE", "")
    deadline = decision.get("deadline_epoch", local_deadline)
    if local_deadline.isdecimal() and deadline.isdecimal():
        deadline = str(min(int(local_deadline), int(deadline)))
    if not deadline.isdecimal() or not 0 < int(deadline) - int(time.time()) <= 20 * 60:
        print("qualification refused: missing, expired or invalid shared work deadline", file=sys.stderr)
        return 1
    decision["deadline_epoch"] = deadline
    deadline_ns = int(deadline) * 1_000_000_000
    # A forward wall-clock step during Git shortens the job. Sample monotonic
    # first so a pause between reads cannot extend the deadline.
    current_offset_ns = time.monotonic_ns() - time.time_ns()
    endpoint_ns = deadline_ns + min(initial_offset_ns, current_offset_ns)
    if inherited_ns is not None:
        endpoint_ns = min(endpoint_ns, inherited_ns)
    elif os.environ.get("GITHUB_ENV"):
        with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as environment:
            print(f"QUALIFICATION_DEADLINE={deadline}", file=environment)
            print(f"CI_BUDGET_MONO_NS={endpoint_ns}", file=environment)
    record = "".join(f"{key}={value}\n" for key, value in decision.items()) + "admitted=true\n"
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        if time.time_ns() >= deadline_ns or time.monotonic_ns() >= endpoint_ns:
            print("qualification refused: job budget exhausted before admission", file=sys.stderr)
            return 1
        output.write(record)
    return 0


if __name__ == "__main__":
    sys.exit(main())
