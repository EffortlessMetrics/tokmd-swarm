"""Run the Linux setup and offline checks with local tools and a cached Node."""
import shutil
import subprocess
import sys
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
        cargo = self.home / "custom cargo"
        self.trace = self.home / "tools.log"
        # Keep downloads and the real rustup out of the fixture's PATH.
        base = self.home / "base"
        base.mkdir(parents=True)
        for name in ("sh", "awk", "ln", "mkdir"):
            (base / name).symlink_to(shutil.which(name))
        self.env = dict(
            HOME=str(self.home), CARGO_HOME=str(cargo), PATH=str(base), TRACE=str(self.trace),
        )
        for name in ("git", "cc"):
            self.tool(base / name, 'test "$1" = --version')
        tools = self.home / ".local/share/tokmd-codex"
        node = tools / "node/v25.1.0"
        self.tool(node / "bin/node", 'echo "v25.1.0"')
        (node.parent / "current").symlink_to(node.name)
        self.tool(tools / "uv/uv", 'echo "uv"')
        self.tool(cargo / "bin/uname", 'echo "x86_64"')
        self.tool(cargo / "bin/curl", """
case "$*" in
    */latest/SHASUMS256.txt) printf '%064d  node-v25.1.0-linux-x64.tar.xz\\n' 0 ;;
    */uv/install.sh) echo 'test -x "$UV_UNMANAGED_INSTALL/uv"' ;;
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

    def invoke(self, *args, missing=""):
        self.trace.write_text("")
        result = subprocess.run(
            [shutil.which("bash"), str(SCRIPT), *args], cwd=self.home, capture_output=True,
            text=True, timeout=10, env=dict(self.env, MISSING=missing),
        )
        self.assertEqual(result.returncode, 8 if missing else 0, result.stderr)
        return self.trace.read_text().splitlines()

    def test_setup_installs_both_gate_components_and_fetches_with_lock(self):
        for _ in range(2):
            calls = self.invoke()
            for name in ("stable", "1.95.0"):
                prefix = f"rustup toolchain install {name} "
                installs = [s for s in calls if s.startswith(prefix)]
                self.assertEqual(len(installs), 1)
                self.assertIn("--component rustfmt,clippy", installs[0])
            self.assertIn("rustup run 1.95.0 cargo fetch --locked --manifest-path Cargo.toml", calls)

    def test_documented_gate_works_in_a_new_shell(self):
        self.invoke()
        gate = "rustup run stable cargo --locked xtask gate --check"
        command = 'export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"\n' + gate
        self.assertIn(command, (ROOT / "CONTRIBUTING.md").read_text())
        subprocess.run(
            [shutil.which("bash"), "-ec", command], cwd=self.home,
            env=self.env, check=True, timeout=10,
        )
        self.assertEqual(self.trace.read_text().splitlines()[-1], gate)

    def test_check_is_offline_and_stops_on_missing_components_or_cache(self):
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
