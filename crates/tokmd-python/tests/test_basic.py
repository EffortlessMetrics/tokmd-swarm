"""Basic tests for tokmd Python bindings."""

import json
import os
from pathlib import Path
import subprocess

import pytest


@pytest.fixture(autouse=True)
def source_tree(tmp_path, monkeypatch):
    """Keep relative scan paths independent of the test runner's directory."""
    home = tmp_path / ".home"
    home.mkdir()
    for name in ("HOME", "USERPROFILE", "XDG_CONFIG_HOME", "APPDATA", "LOCALAPPDATA"):
        monkeypatch.setenv(name, str(home))
    for name in tuple(os.environ):
        if name.startswith(("GIT_", "TOKMD_", "TOKEI_")):
            monkeypatch.delenv(name)
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", os.devnull)
    src = tmp_path / "src"
    src.mkdir()
    (src / "lib.rs").write_text("pub fn sample() {}\n", encoding="utf-8")
    (tmp_path / "tokei.toml").write_text(
        'types = ["Rust"]\nno_ignore_parent = true\n', encoding="utf-8"
    )
    monkeypatch.chdir(tmp_path)


def test_import():
    """Test that the module can be imported."""
    import tokmd

    assert tokmd is not None
    if prefix := os.environ.get("EXPECTED_TOKMD_WHEEL_PREFIX"):
        from tokmd import _tokmd

        for module in (tokmd, _tokmd):
            origin = Path(module.__file__).resolve()
            assert origin.is_relative_to(Path(prefix).resolve()), origin


def test_version():
    """Test version returns a valid string."""
    import tokmd

    v = tokmd.version()
    assert isinstance(v, str)
    assert len(v) > 0
    assert "." in v  # Should look like semver


def test_schema_version():
    """Test schema_version returns an integer."""
    import tokmd

    sv = tokmd.schema_version()
    assert isinstance(sv, int)
    assert sv >= 1


def test_module_attributes():
    """Test module has expected attributes."""
    import tokmd

    assert hasattr(tokmd, "__version__")
    assert hasattr(tokmd, "SCHEMA_VERSION")
    assert hasattr(tokmd, "TokmdError")
    assert "cockpit" in tokmd.__all__
    assert callable(tokmd.cockpit)


def test_run_json_version():
    """The low-level API preserves the core success envelope."""
    import tokmd

    result = json.loads(tokmd.run_json("version", "{}"))
    assert result["ok"] is True
    assert "error" not in result
    assert result["data"]["version"] == tokmd.version()
    assert result["data"]["schema_version"] == tokmd.schema_version()


def test_run_json_invalid_mode():
    """An unknown mode returns the core error envelope."""
    import tokmd

    result = json.loads(tokmd.run_json("invalid_mode", "{}"))
    assert result["ok"] is False
    assert "data" not in result
    assert result["error"]["code"] == "unknown_mode"
    assert "invalid_mode" in result["error"]["message"]


def test_run_json_invalid_json():
    """Python validates the JSON argument before dispatching to core."""
    import tokmd

    with pytest.raises(ValueError, match="Invalid JSON in args_json"):
        tokmd.run_json("lang", "not valid json")


def test_lang_basic():
    """Test lang function with defaults."""
    import tokmd

    result = tokmd.lang(paths=["src"])

    assert result["mode"] == "lang"
    assert "schema_version" in result
    assert "rows" in result
    assert isinstance(result["rows"], list)
    assert [row["lang"] for row in result["rows"]] == ["Rust"]


def test_lang_with_top():
    """Test lang function with top parameter."""
    import tokmd

    result = tokmd.lang(paths=["src"], top=2)

    # Should have at most 2 real rows (+ possibly "Other")
    assert len(result["rows"]) <= 3


def test_module_basic():
    """Test module function with defaults."""
    import tokmd

    result = tokmd.module(paths=["src"])

    assert result["mode"] == "module"
    assert "rows" in result
    assert isinstance(result["rows"], list)


def test_export_basic():
    """Test export function with defaults."""
    import tokmd

    result = tokmd.export(paths=["src"])

    assert result["mode"] == "export"
    assert "rows" in result
    assert isinstance(result["rows"], list)


def test_run_function():
    """Test the generic run function."""
    import tokmd

    result = tokmd.run("lang", {"paths": ["src"]})

    assert result["mode"] == "lang"
    assert "rows" in result


def test_run_function_error():
    """Test run function raises TokmdError on error."""
    import tokmd

    with pytest.raises(tokmd.TokmdError):
        tokmd.run("invalid_mode", {})


def test_cockpit_compares_git_revisions():
    """Exercise the public wheel import against two disposable commits."""
    import tokmd

    def git(*args):
        subprocess.run(
            [
                "git",
                "-c", "maintenance.auto=false",
                "-c", "user.name=Fixture",
                "-c", "user.email=fixture@example.invalid",
                *args,
            ],
            check=True,
        )

    git("init", "-q", "-b", "main")
    git("add", "--force", "--", "src/lib.rs")
    git("commit", "-qm", "base")
    with Path("src/lib.rs").open("a", encoding="utf-8") as source:
        source.write("pub fn added() {}\n")
    git("commit", "-qam", "change")

    result = tokmd.cockpit(base="HEAD~1", head="HEAD", range_mode="two-dot")
    assert result["mode"] == "cockpit"
    assert result["base_ref"] == "HEAD~1"
    assert result["head_ref"] == "HEAD"
    surface = result["change_surface"]
    assert surface["commits"] == surface["files_changed"] == 1
    assert surface["insertions"] == 1
    assert surface["deletions"] == 0

    health = result["code_health"]
    assert type(health["score"]) is int and 0 <= health["score"] <= 100
    assert health["grade"] in {"A", "B", "C", "D", "F"}
    assert health["complexity_indicator"] == "low"
    assert health["large_files_touched"] == 0
    assert health["warnings"] == []

    risk = result["risk"]
    assert type(risk["score"]) is int and 0 <= risk["score"] <= 100
    assert risk["level"] == "low"
    assert risk["hotspots_touched"] == []
    assert risk["bus_factor_warnings"] == []


def test_diff_accepts_paths():
    """Compare two source paths through the public wrapper."""
    import tokmd

    result = tokmd.diff("src", "src")
    assert result["mode"] == "diff"
    assert result["from_source"] == result["to_source"] == "src"
    assert result["totals"]["delta_code"] == 0


def test_diff_rejects_missing_endpoint():
    """Both inputs are required, even when the first path exists."""
    import tokmd

    with pytest.raises(tokmd.TokmdError):
        tokmd.diff("src")


class TestLangOptions:
    """Test various lang function options."""

    def test_files_option(self):
        import tokmd

        result = tokmd.lang(paths=["src"], files=True)
        assert result["args"]["with_files"] is True

    def test_children_collapse(self):
        import tokmd

        result = tokmd.lang(paths=["src"], children="collapse")
        assert result["args"]["children"] == "collapse"

    def test_children_separate(self):
        import tokmd

        result = tokmd.lang(paths=["src"], children="separate")
        assert result["args"]["children"] == "separate"


class TestModuleOptions:
    """Test various module function options."""

    def test_module_roots(self):
        import tokmd

        result = tokmd.module(paths=["src"], module_roots=["crates"])
        assert "crates" in result["args"]["module_roots"]

    def test_module_depth(self):
        import tokmd

        result = tokmd.module(paths=["src"], module_depth=3)
        assert result["args"]["module_depth"] == 3


class TestExportOptions:
    """Test various export function options."""

    def test_min_code(self):
        import tokmd

        result = tokmd.export(paths=["src"], min_code=100)
        assert result["args"]["min_code"] == 100

    def test_max_rows(self):
        import tokmd

        result = tokmd.export(paths=["src"], max_rows=10)
        assert result["args"]["max_rows"] == 10

    def test_meta_and_strip_prefix_are_accepted(self):
        import tokmd

        result = tokmd.export(paths=["src"], meta=False, strip_prefix="src")
        assert result["args"]["strip_prefix"] == "src"
