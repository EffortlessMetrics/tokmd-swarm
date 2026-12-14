"""Run the Linux setup and offline checks with local tools and a tiny Node archive."""
import hashlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "docs/agent-workflows/codex-cloud-setup.sh"


@unittest.skipUnless(sys.platform.startswith("linux"), "the Cloud setup targets Linux")
class CloudSetup(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name) / "cloud user"
        cargo = self.home / "Dev Tools/cargo"
        self.trace = self.home / "tools.log"
        # Keep downloads and the real rustup out of the fixture's PATH.
        base = self.home / "base"
        base.mkdir(parents=True)
        for name in ("bash", "sh", "awk", "ln", "mkdir", "sort", "tail", "readlink"):
            (base / name).symlink_to(shutil.which(name))
        self.env = dict(
            HOME=str(self.home), CARGO_HOME=str(cargo), PATH=str(base), TRACE=str(self.trace),
        )
        for name in ("git", "cc"):
            self.tool(base / name, 'test "$1" = --version')
        tools = self.home / ".local/share/tokmd-codex"
        self.node = tools / "node/v25.1.0"
        self.env.update(NODE_ARCHIVE="node-v25.1.0-linux-x64.tar.xz", SHA256="0" * 64)
        self.tool(tools / "uv/uv", 'echo "uv"')
        self.tool(cargo / "bin/uname", 'echo "x86_64"')
        self.tool(cargo / "bin/curl", """
case "$*" in
    */latest/SHASUMS256.txt)
        if [ -n "$NODE_RELEASES" ]; then
            printf '%s\\n' "$NODE_RELEASES"
        else
            printf '%s  %s\\n' "$SHA256" "$NODE_ARCHIVE"
        fi ;;
    */v25.1.0/"$NODE_ARCHIVE -o "*)
        while [ "$1" != "-o" ]; do shift; done
        cp "$HOME/$NODE_ARCHIVE" "$2" ;;
    *https://sh.rustup.rs)
        echo 'test "$*" = "-y --default-toolchain none --no-modify-path" || exit 7'
        echo 'cp "$HOME/rustup-fixture" "$CARGO_HOME/bin/rustup"' ;;
    */uv/install.sh)
        echo 'mkdir -p "$UV_UNMANAGED_INSTALL"'
        echo 'test -x "$UV_UNMANAGED_INSTALL/uv" || cp "$HOME/uv-fixture" "$UV_UNMANAGED_INSTALL/uv"' ;;
    *) exit 5 ;;
esac""")
        self.tool(cargo / "bin/rustup", """
case "$*" in
    *--version|*"cargo metadata"*) test "$RUSTUP_AUTO_INSTALL" = 0; test "$CARGO_NET_OFFLINE" = true ;;
esac
if [ "$*" = "$MISSING" ]; then exit 8; fi""")

    def tool(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text('#!/bin/sh\nset -e\necho "${0##*/} $*" >> "$TRACE"\n' + body + '\n')
        path.chmod(0o755)

    def cache_node(self):
        self.tool(self.node / "bin/node", 'echo "v25.1.0"')
        (self.node.parent / "current").symlink_to(self.node.name)

    def invoke(self, *args, missing="", expected=0):
        self.trace.write_text("")
        result = subprocess.run(
            [shutil.which("bash"), str(SCRIPT), *args], cwd=self.home, capture_output=True,
            text=True, timeout=10, env=dict(self.env, MISSING=missing),
        )
        self.assertEqual(result.returncode, 8 if missing else expected, result.stderr)
        return self.trace.read_text().splitlines()

    def test_cold_setup_verifies_extracts_and_activates_node(self):
        for name in ("cp", "mktemp", "mv", "rm", "sha256sum", "tar", "xz"):
            (self.home / "base" / name).symlink_to(shutil.which(name))
        archive = self.home / self.env["NODE_ARCHIVE"]
        source = self.home / "node-v25.1.0-linux-x64"
        self.tool(source / "bin/node", 'echo "v25.1.0"')
        with tarfile.open(archive, "w:xz") as bundle:
            bundle.add(source, arcname=source.name)

        current = self.node.parent / "current"
        # A mismatched checksum must neither install nor activate the archive.
        self.invoke(expected=1)
        self.assertFalse(self.node.exists())
        self.assertFalse(current.is_symlink())
        self.env["SHA256"] = hashlib.sha256(archive.read_bytes()).hexdigest()
        calls = self.invoke()
        self.assertIn("node --version", calls)
        self.assertTrue(current.is_symlink())
        self.assertEqual(current.resolve(), self.node)
        self.assertEqual((current / "bin/node").read_bytes(), (source / "bin/node").read_bytes())
        self.assertFalse(list(self.node.parent.glob(".install.*")))
        self.assertIn("node --version", self.invoke("--check"))

    def test_bootstrap_installs_missing_rustup_and_uv_and_checks_the_tools(self):
        self.cache_node()
        (self.home / "base/cp").symlink_to(shutil.which("cp"))
        rustup = Path(self.env["CARGO_HOME"]) / "bin/rustup"
        uv = self.home / ".local/share/tokmd-codex/uv/uv"
        rustup.rename(self.home / "rustup-fixture")
        uv.rename(self.home / "uv-fixture")
        calls = self.invoke()
        self.assertTrue(rustup.is_file() and uv.is_file())
        self.assertTrue(any("https://sh.rustup.rs" in call for call in calls))
        self.assertTrue(any("https://astral.sh/uv/install.sh" in call for call in calls))
        self.assertIn("uv --version", calls)
        self.assertIn("rustup run 1.95.0 cargo metadata --locked --offline --format-version 1", calls)

    def test_wrong_cached_node_version_does_not_replace_the_active_version(self):
        self.cache_node()
        bad = self.node.parent / "v25.11.0"
        self.tool(bad / "bin/node", 'echo "v25.9.0"')
        self.env["NODE_RELEASES"] = f"{'a' * 64}  node-v25.11.0-linux-x64.tar.xz"
        self.invoke(expected=1)
        self.assertEqual((self.node.parent / "current").resolve(), self.node)
        self.tool(self.node / "bin/node", 'echo "v25.9.0"')
        calls = self.invoke("--check", expected=1)
        self.assertFalse(any(call.startswith("curl ") for call in calls))

    def test_latest_node_prefers_the_highest_stable_version_for_this_architecture(self):
        # The newest eligible archive is neither the first nor the last match.
        # Sorting the names as plain text would pick 25.9 over 25.11.
        self.cache_node()
        selected = self.node.parent / "v25.11.0"
        self.tool(selected / "bin/node", 'echo "v25.11.0"')
        records = [
            "node-v25.1.0-linux-x64.tar.xz",
            "node-v25.9.0-linux-x64.tar.xz",
            "node-v25.11.0-linux-x64.tar.xz",
            "node-v25.10.2-linux-x64.tar.xz",
            "node-v26.0.0-rc.1-linux-x64.tar.xz",
            "node-v26.0.0-linux-arm64.tar.xz",
        ]
        self.env["NODE_RELEASES"] = "\n".join(f"{'a' * 64}  {name}" for name in records)
        calls = self.invoke()
        self.assertIn("node --version", calls)
        self.assertEqual((self.node.parent / "current").resolve(), selected)

    def test_setup_installs_both_gate_components_and_fetches_with_lock(self):
        self.cache_node()
        for _ in range(2):
            calls = self.invoke()
            for name in ("stable", "1.95.0"):
                prefix = f"rustup toolchain install {name} "
                installs = [s for s in calls if s.startswith(prefix)]
                self.assertEqual(len(installs), 1)
                self.assertIn("--component rustfmt,clippy", installs[0])
            self.assertIn("rustup run 1.95.0 cargo fetch --locked --manifest-path Cargo.toml", calls)

    def test_documented_gate_works_in_a_new_shell(self):
        self.cache_node()
        self.invoke()
        gate = "rustup run stable cargo --locked xtask gate --check"
        command = 'export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"\n' + gate
        guide = (ROOT / "CONTRIBUTING.md").read_text(encoding="utf-8")
        section = guide.split("### Codex Cloud (Linux)\n", 1)[1].split("\n### ", 1)[0]
        blocks = re.findall(r"^```bash\n(.*?)\n```$", section, re.MULTILINE | re.DOTALL)
        install = "bash docs/agent-workflows/codex-cloud-setup.sh"
        restore = 'export CARGO_HOME="$HOME/Dev Tools/cargo"'
        tools = ('"$HOME/.local/share/tokmd-codex/node/current/bin/node" --version\n'
                 '"$HOME/.local/share/tokmd-codex/uv/uv" --version')
        # Validate the full sequence before running only the offline examples.
        self.assertEqual(blocks, [install, tools, restore, install + " --check", command])
        env = self.env.copy()
        env.pop("CARGO_HOME")
        self.trace.write_text("")
        subprocess.run(
            [shutil.which("bash"), "-ec", "\n".join(blocks[1:])],
            cwd=ROOT, env=env, check=True, capture_output=True, timeout=10,
        )
        calls = self.trace.read_text().splitlines()
        self.assertEqual(calls[:2], ["node --version", "uv --version"])
        self.assertIn("rustup run 1.95.0 cargo metadata --locked --offline --format-version 1", calls)
        self.assertEqual(calls[-1], gate)

    def test_check_is_offline_and_stops_on_missing_components_or_cache(self):
        self.cache_node()
        metadata = "run 1.95.0 cargo metadata --locked --offline --format-version 1"
        required = [f"run {channel} cargo {component} --version"
                    for channel in ("stable", "1.95.0") for component in ("fmt", "clippy")]
        for missing in ["", *required, metadata]:
            with self.subTest(missing=missing):
                calls = self.invoke("--check", missing=missing)
                self.assertFalse(any(s.startswith(("curl ", "rustup toolchain ")) for s in calls))
                self.assertEqual(calls[-1], f"rustup {missing or metadata}")
                if not missing:
                    for tool in ("git", "cc", "node", "uv"):
                        self.assertIn(f"{tool} --version", calls)
                    for command in required:
                        self.assertIn("rustup " + command, calls)


if __name__ == "__main__":
    unittest.main()
