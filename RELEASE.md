# Release Process

This repository uses a lockstep microcrate publishing model.
All publishable workspace crates share the same version.

This is the short entry point. The [release checklist](docs/releases/release-checklist.md)
is the full procedure, including the publication import and candidate proof.

## Publishing Order

Publish order is derived automatically from workspace dependency topology.
Do not maintain a hard-coded list by hand.

Preview the exact order:

```bash
cargo xtask publish --plan
```

## Steps to Release

1. **Bump version**

```bash
cargo xtask bump <MAJOR.MINOR.PATCH>
```

2. **Update changelog**
- Ensure `CHANGELOG.md` has an entry for the release version.

3. **Commit release changes**

```bash
git commit -am "chore: release vX.Y.Z"
git push
```

4. **Run release preflight**

```bash
cargo xtask publish --dry-run
```

This performs:
- git-clean check
- workspace version consistency check
- changelog version check
- full workspace tests (`--all-features`, excluding `tokmd-fuzz`)
- local package validation (`cargo package --list`) for each publishable crate

5. **Push the release tag**

Complete the publication import and the candidate proof in the
[release checklist](docs/releases/release-checklist.md) first. Then, in a checkout
whose `origin` is `EffortlessMetrics/tokmd`, tag the verified commit:

```bash
git tag vX.Y.Z <verified-commit>
git push origin vX.Y.Z
```

This triggers `.github/workflows/release.yml`, which:
1. Builds the release binaries and the WASM archive
2. Creates a GitHub release that is not yet marked latest
3. Publishes the crates with `xtask publish` and saves a publication receipt
4. Publishes the verified container image under the exact tag
5. Runs the Action and release consumer checks
6. Marks the release latest, then moves the `v1` tag and the container aliases

Release candidate tags skip steps 3 and 6.

Do not run `cargo xtask publish --yes` locally as a release step. It uploads real
crates outside this workflow, without its candidate and consumer checks.
If publication stops partway, follow
[Receipt-backed publication resume](docs/release-readiness.md#receipt-backed-publication-resume).

## Verification

Before releasing, ensure:
- `cargo fmt-check` passes.
- `cargo gate-check` passes (workspace-wide fmt/check/clippy/test compile gates).
- `cargo xtask publish --dry-run` passes end-to-end.

On Windows, prefer the repo-native quality commands above over raw `cargo fmt --all`; the workspace can exceed formatter argv limits and the release docs should reflect the supported path.

## After Release

Once the tag-driven release completes:

1. Verify the GitHub release and release workflow succeeded.
2. Confirm representative crates show the new version on crates.io.
3. Restore a fresh `## [Unreleased]` section in `CHANGELOG.md` if the release branch changed it materially.
4. Update planning docs (`docs/NOW.md`, `ROADMAP.md`) so they describe the next active horizon rather than the just-shipped release.
5. Prune temporary release branches/worktrees so `main` is the only active lane again.
