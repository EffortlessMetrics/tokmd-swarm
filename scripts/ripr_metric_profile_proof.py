"""Run the RIPR inventory profile against a two-commit corpus and a clean RIPR checkout."""

import argparse
import glob
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

RIPR_REMOTE = "https://github.com/EffortlessMetrics/ripr-swarm.git"
ROOTS = ("crates/ripr/src", "editors/vscode/src", "xtask/src")
EXCLUSIONS = {
    "generated": ["**/generated/**", "**/*.generated.rs", "**/*.generated.ts"],
    "test": [
        "**/test/**", "**/tests/**", "**/*_test.rs", "**/*_tests.rs",
        "**/*.test.ts", "**/*.spec.ts",
    ],
    "fixture": ["**/fixture/**", "**/fixtures/**"],
    "vendored": ["**/vendor/**", "**/vendored/**", "**/node_modules/**"],
    "build-output": ["**/dist/**", "**/out/**", "**/target/**"],
}
METRICS = {"file.lines": "lines", "file.code": "lines", "module.lines": "lines", "module.files": "files"}
OPTIONS = ["--config", "none", "--no-ignore", "--no-progress", "--profile", "ripr_inventory_v1"]
CONFIG = b"""[view.ripr_inventory_v1]
format = "json"
module_roots = ["crates", "editors"]
module_depth = 2
children = "parents-only"
top = 0
min_code = 0
max_rows = 0
redact = "none"
meta = true
"""
MAIN = "crates/ripr/src/lib.rs"
OLD = "crates/ripr/src/old.rs"
RENAMED = "crates/ripr/src/renamed.rs"
REMOVED = "crates/ripr/src/removed.rs"
EXTRACTED = "crates/ripr/src/leaf.rs"
TS = "editors/vscode/src/extension.ts"
XTASK = "xtask/src/main.rs"
EMBEDDED = "xtask/src/example.md"
# Each rule has a path that no other rule excludes. The names below the
# table are selected by v1 even though they can contain tests and fixtures.
RULE_CONTROLS = {
    "**/generated/**": "crates/ripr/src/generated/table.rs",
    "**/*.generated.rs": "crates/ripr/src/schema.generated.rs",
    "**/*.generated.ts": "editors/vscode/src/schema.generated.ts",
    "**/test/**": "xtask/src/test/example.rs",
    "**/tests/**": "crates/ripr/src/nested/tests/check.rs",
    "**/*_test.rs": "crates/ripr/src/cli_test.rs",
    "**/*_tests.rs": "crates/ripr/src/cli_tests.rs",
    "**/*.test.ts": "editors/vscode/src/client.test.ts",
    "**/*.spec.ts": "editors/vscode/src/client.spec.ts",
    "**/fixture/**": "xtask/src/fixture/example.rs",
    "**/fixtures/**": "crates/ripr/src/fixtures/example.rs",
    "**/vendor/**": "crates/ripr/src/vendor/example.rs",
    "**/vendored/**": "xtask/src/vendored/helper.rs",
    "**/node_modules/**": "editors/vscode/src/node_modules/a/index.ts",
    "**/dist/**": "editors/vscode/src/dist/index.ts",
    "**/out/**": "xtask/src/out/artifact.rs",
    "**/target/**": "crates/ripr/src/target/output.rs",
}
# Preserve the representative path per category in earlier proof records.
CONTROL = {
    "generated": RULE_CONTROLS["**/generated/**"],
    "test": RULE_CONTROLS["**/tests/**"],
    "fixture": RULE_CONTROLS["**/fixtures/**"],
    "vendored": RULE_CONTROLS["**/vendor/**"],
    "build-output": RULE_CONTROLS["**/out/**"],
}
SELECTED_NAMES = ("tests.rs", "fixtures.rs")
NAMED_TESTS = "crates/ripr/src/nested/tests.rs"
NAMED_FIXTURES = "xtask/src/fixtures.rs"


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def file_digest(path):
    hasher = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            hasher.update(chunk)
    return hasher.hexdigest()


def invoke(args, cwd, env):
    return subprocess.run(args, cwd=cwd, env=env, check=True, capture_output=True, timeout=60).stdout


def git(cwd, env, *args):
    return invoke(["git", "--no-optional-locks", *args], cwd, env).decode()


def require(condition, description):
    if not condition:
        raise RuntimeError(description)


def scan(binary, repo, env, mode, exclusions):
    # The scanner matches absolute names. Only an 'out' or 'target' inside
    # the checkout belongs to the profile, even when TMPDIR has that name.
    location = repo.as_posix().lstrip("/").replace("\\", "\\\\")
    prefix = glob.escape(location).replace("{", "[{]").replace("}", "[}]")
    exclusions = [f"**/{prefix}/{rule}" for rule in exclusions]
    args = [binary, *OPTIONS, mode]
    for pattern in exclusions:
        args += ["--exclude", pattern]
    if mode == "export":
        args += ["--strip-prefix", "."]
    result = json.loads(invoke(args + list(ROOTS), repo, env))
    require(
        result["schema_version"] == 2 and result["status"] == "complete" and not result["warnings"],
        f"incomplete or unsupported {mode} receipt",
    )
    require(
        result["args"]["children"] == "parents-only"
        and result["args"]["module_roots"] == ["crates", "editors"]
        and result["args"]["module_depth"] == 2
        and result["scan"]["excluded"] == exclusions,
        f"unexpected resolved profile in {mode} receipt",
    )
    del result["generated_at_ms"]
    return result


def checkout_identity(repo, env):
    require(not git(repo, env, "status", "--porcelain", "--untracked-files=all"), f"dirty checkout: {repo}")
    return {
        "head": git(repo, env, "rev-parse", "HEAD").strip(),
        "remote": git(repo, env, "remote", "get-url", "origin").strip(),
    }


def tracked_files(repo, env, head):
    tree = {}
    for entry in git(repo, env, "ls-tree", "-r", "-z", head, "--", *ROOTS).split("\0"):
        if entry:
            attrs, path = entry.split("\t", 1)
            mode, kind, oid = attrs.split()
            if kind == "blob" and mode in ("100644", "100755"):
                tree[path] = oid
    return tree


def count_lines(data):
    """A final nonempty fragment contributes a physical line but no LF."""
    lf = data.count(b"\n")
    return lf, lf + int(bool(data) and not data.endswith(b"\n"))


def check_tree_bytes(repo, tree, object_format, *, line_counts=None):
    for path, expected in tree.items():
        target = repo / path
        require(target.is_file() and target.resolve() == target, f"missing or redirected HEAD file: {path}")
        data = target.read_bytes()
        oid = hashlib.new(object_format, f"blob {len(data)}\0".encode() + data).hexdigest()
        require(oid == expected, f"checkout bytes differ from HEAD: {path}")
        if line_counts is not None:
            line_counts[path] = count_lines(data)


def line_comparison(files, counts):
    """Compare the same selected paths. Never add excluded paths or child rows."""
    parents = newlines = physical = 0
    differences = []
    for path, row in sorted(files.items()):
        parent = row["lines"]
        lf, lines = counts[path]
        parents += parent
        newlines += lf
        physical += lines
        if parent != lines or lf != lines:
            differences.append((parent, lf, lines, path))
    return (parents, newlines, physical), differences


def report_lines(live, counts, tool_digest):
    files = live["files"]
    (parents, newlines, physical), differences = line_comparison(files, counts)
    print(f"RIPR {live['repository']['head']}  tokmd SHA-256 {tool_digest}", file=sys.stderr)
    print(f"{len(files)} selected of {len(counts)} tracked regular files under the roots", file=sys.stderr)
    print(f"{parents} parent lines, {newlines} LF bytes, {physical} physical lines", file=sys.stderr)
    print(f"{len(differences)} files with different counts", file=sys.stderr)
    print("parent\tLF\tphysical\tpath", file=sys.stderr)
    for parent, lf, lines, path in differences:
        print(parent, lf, lines, json.dumps(path), sep="\t", file=sys.stderr)


def observe(binary, repo, env, exclusions, *, line_counts=None):
    identity = checkout_identity(repo, env)
    tree = tracked_files(repo, env, identity["head"])
    object_format = git(repo, env, "rev-parse", "--show-object-format").strip()
    check_tree_bytes(repo, tree, object_format)
    exports = scan(binary, repo, env, "export", exclusions)
    modules = scan(binary, repo, env, "module", exclusions)
    require(exports == scan(binary, repo, env, "export", exclusions), "export reproduction differs")
    require(modules == scan(binary, repo, env, "module", exclusions), "module reproduction differs")
    require(identity == checkout_identity(repo, env), "checkout identity changed during scans")
    check_tree_bytes(repo, tree, object_format, line_counts=line_counts)

    files = {}
    totals = {}
    for row in exports["rows"]:
        path = row["path"]
        require(row["kind"] == "parent", f"unexpected embedded contribution for {path}")
        require(path in tree and "\\" not in path and path not in files, f"invalid file identity: {path}")
        files[path] = {key: row[key] for key in ("module", "lines", "code")}
        files[path]["blob"] = tree[path]
        total = totals.setdefault(row["module"], {"files": 0, "lines": 0})
        total["files"] += 1
        total["lines"] += row["lines"]

    observed_modules = {
        row["module"]: {key: row[key] for key in ("files", "lines")}
        for row in modules["rows"]
    }
    require(len(observed_modules) == len(modules["rows"]), "duplicate module row")
    require(totals == observed_modules, "module identities or totals differ from export")

    # These are subsets of the measured rows. Do not add them to module
    # totals or use the basename as a claim about the contents of a file.
    by_name = {}
    for name in SELECTED_NAMES:
        rows = [row for path, row in files.items() if path.rsplit("/", 1)[-1] == name]
        by_name[name] = {"files": len(rows), "lines": sum(row["lines"] for row in rows)}
    return {"repository": identity, "tokmd": exports["tool"], "files": files,
            "modules": observed_modules, "selected_basenames": by_name}


def write(root, path, content):
    target = root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(content.encode())


def corpus(binary, root, env, exclusions):
    root.mkdir()
    git(root, env, "init", "-q", "--template=", "--object-format=sha1")
    git(root, env, "remote", "add", "origin", "https://example.invalid/ripr-profile-corpus.git")
    require(len(exclusions) == len(set(exclusions)) and set(exclusions) == RULE_CONTROLS.keys(),
            "each exclusion needs a rule control")
    require(len(set(RULE_CONTROLS.values())) == len(exclusions), "duplicate rule control path")
    for path in (REMOVED, XTASK, NAMED_FIXTURES, *RULE_CONTROLS.values()):
        write(root, path, "fn example() {}\n")
    write(root, NAMED_TESTS, "#[test]\nfn example() {}\n")
    write(root, OLD, "fn rename_origin() {}\n")
    write(root, MAIN, "// comment\n\nfn retained() {}\nfn extracted() {}\n")
    write(root, TS, "export const extension = 1;\n")
    write(root, EMBEDDED, "# Example\n\n```rust\nfn embedded() {}\n```\n")
    git(root, env, "add", ".")
    git(root, env, "commit", "-qm", "base")
    counts = {}
    base = observe(binary, root, env, exclusions, line_counts=counts)
    common = {MAIN, TS, XTASK, EMBEDDED, NAMED_TESTS, NAMED_FIXTURES}
    require(set(base["files"]) == common | {OLD, REMOVED}, "unexpected base selection")
    require(base["selected_basenames"] == {
        "tests.rs": {"files": 1, "lines": 2},
        "fixtures.rs": {"files": 1, "lines": 1},
    }, "selected basename counts differ")
    markdown = base["files"][EMBEDDED]
    require((markdown["lines"], markdown["code"]) == (5, 1), "embedded Rust must count once")
    require(set(counts) == set(base["files"]) | set(RULE_CONTROLS.values()), "missing verified corpus files")
    require(line_comparison(base["files"], counts) == ((16, 16, 16), []), "unexpected corpus line totals")
    # Exercise each difference independently of the installed parser version.
    require(count_lines(b"") == (0, 0) and count_lines(b"\r\n\n") == (2, 2), "empty or CRLF line count")
    require(line_comparison(
        {"b": {"lines": 2}, "a": {"lines": 1}},
        {"a": count_lines(b"one\ntwo\n"), "b": count_lines(b"one\ntwo")},
    ) == ((3, 3, 4), [(1, 2, 2, "a"), (2, 1, 2, "b")]), "lost scanner or final-line difference")

    def check_removal(rules):
        remaining = [rule for rule in exclusions if rule not in rules]
        control = scan(binary, root, env, "export", remaining)
        selected = [row["path"] for row in control["rows"]]
        expected = set(base["files"]) | {RULE_CONTROLS[rule] for rule in rules}
        require(len(selected) == len(expected) and set(selected) == expected,
                f"removing {rules} must select only their own additional files")

    require(CONTROL.keys() == EXCLUSIONS.keys(), "missing category control")
    for category, rules in EXCLUSIONS.items():
        require(CONTROL[category] in {RULE_CONTROLS[rule] for rule in rules},
                f"missing representative file for {category}")
        check_removal(rules)
        for pattern in rules:
            check_removal([pattern])

    git(root, env, "mv", OLD, RENAMED)
    git(root, env, "rm", "-q", REMOVED)
    write(root, MAIN, "// comment\n\nfn retained() {}\n")
    write(root, EXTRACTED, "fn extracted() {}\n")
    git(root, env, "add", ".")
    git(root, env, "commit", "-qm", "head")
    head = observe(binary, root, env, exclusions)
    diff = git(root, env, "diff", "--name-status", "--find-renames=100%", "HEAD^", "HEAD")
    require(set(head["files"]) == common | {RENAMED, EXTRACTED}, "unexpected head selection")
    require(head["selected_basenames"] == base["selected_basenames"], "split changed name subsets")
    require(f"R100\t{OLD}\t{RENAMED}" in diff.splitlines(), "missing exact rename")
    require(f"D\t{REMOVED}" in diff.splitlines(), "missing deletion")
    require(base["files"][OLD]["blob"] == head["files"][RENAMED]["blob"], "rename lost blob identity")
    require((base["files"][MAIN]["lines"], base["files"][MAIN]["code"]) == (4, 2), "base line units")
    require((head["files"][MAIN]["lines"], head["files"][EXTRACTED]["lines"]) == (3, 1),
            "extraction did not move one line")
    require({head["files"][p]["module"] for p in (MAIN, EXTRACTED)} == {"crates/ripr"},
            "split lost the module identity")
    require(head["modules"]["crates/ripr"]["lines"] == base["modules"]["crates/ripr"]["lines"] - 1,
            "module delta should reflect the deletion")
    require(head["files"][TS]["module"] == "editors/vscode", "incorrect editor module identity")
    git(root, env, "update-index", "--skip-worktree", TS)
    (root / TS).unlink()
    require(checkout_identity(root, env) == head["repository"], "missing-file control must appear clean")
    try:
        observe(binary, root, env, exclusions)
    except RuntimeError as error:
        require(str(error) == f"missing or redirected HEAD file: {TS}", "unexpected missing-file failure")
    else:
        raise RuntimeError("accepted a missing tracked file")
    return {"base": base, "head": head, "changes": diff.splitlines(),
            "category_controls": CONTROL, "rule_controls": RULE_CONTROLS}


def build_tokmd():
    # Read Cargo's executable path so a custom target directory also works.
    result = subprocess.run(
        ["cargo", "build", "--locked", "-p", "tokmd", "--bin", "tokmd",
         "--message-format=json-render-diagnostics"],
        cwd=Path(__file__).resolve().parents[1], stdout=subprocess.PIPE, check=True,
    )
    for entry in map(json.loads, result.stdout.splitlines()):
        if (entry["reason"] == "compiler-artifact" and entry.get("executable")
                and entry["target"]["name"] == "tokmd"):
            return Path(entry["executable"])
    raise RuntimeError("cargo did not emit the tokmd binary")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus-only", action="store_true",
                        help="Run the local controls only. Build tokmd if no binary was supplied.")
    parser.add_argument("--compare-lines", action="store_true",
                        help="Compare selected parent lines, LF bytes and physical lines on stderr.")
    parser.add_argument("tokmd", type=Path, nargs="?")
    parser.add_argument("ripr", type=Path, nargs="?")
    parser.add_argument("ripr_head", nargs="?")
    args = parser.parse_args()
    if args.corpus_only:
        if args.compare_lines:
            parser.error("--compare-lines requires a RIPR checkout")
        if args.ripr is not None:
            parser.error("--corpus-only takes at most a tokmd binary")
    elif not args.ripr_head:
        parser.error("provide a tokmd binary, RIPR checkout and exact HEAD, or use --corpus-only")
    binary = (args.tokmd or build_tokmd()).resolve(strict=True)
    env = {key: value for key, value in os.environ.items() if not key.startswith(("GIT_", "TOKMD_"))}
    with tempfile.TemporaryDirectory() as temp:
        tmp = Path(temp).resolve(strict=True)
        config = tmp / "tokmd.toml"
        config.write_bytes(CONFIG)
        env.update({
            "TOKMD_CONFIG": str(config), "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_AUTHOR_NAME": "Profile Corpus", "GIT_AUTHOR_EMAIL": "corpus@example.invalid",
            "GIT_COMMITTER_NAME": "Profile Corpus", "GIT_COMMITTER_EMAIL": "corpus@example.invalid",
            "GIT_AUTHOR_DATE": "2000-01-01T00:00:00Z", "GIT_COMMITTER_DATE": "2000-01-01T00:00:00Z",
        })
        if not args.corpus_only:
            ripr = args.ripr.resolve(strict=True)
            expected = {"head": args.ripr_head, "remote": RIPR_REMOTE}
            require(checkout_identity(ripr, env) == expected, "RIPR checkout does not match the requested origin and HEAD")
        tool_digest = file_digest(binary)
        exclusions = [pattern for rules in EXCLUSIONS.values() for pattern in rules]
        # Keep the corpus below an excluded ancestor as a standing control.
        parent = tmp / "target"
        parent.mkdir()
        sample = corpus(binary, parent / "corpus", env, exclusions)
        live = None
        counts = {} if args.compare_lines else None
        if not args.corpus_only:
            live = observe(binary, ripr, env, exclusions, line_counts=counts)
            require(live["repository"] == expected and live["files"], "missing or mismatched RIPR result")
        require(file_digest(binary) == tool_digest, "tokmd executable changed during the proof")
        if live is not None and counts is not None:
            report_lines(live, counts, tool_digest)
        print(canonical({
            "profile": "ripr_inventory_v1",
            "metric_definition_version": 1,
            "metric_units": METRICS,
            "profile_sha256": digest(canonical([CONFIG.decode(), ROOTS, OPTIONS])),
            "exclusions_sha256": digest(canonical(list(EXCLUSIONS.items()))),
            "tokmd_binary_sha256": tool_digest,
            "corpus": sample,
            "ripr": live,
        }).decode())


if __name__ == "__main__":
    main()
