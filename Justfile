# tokmd justfile - shortcuts for common tasks
# See https://just.systems for installation

# Default recipe: show available recipes
default:
    @just --list

# Preview publish order without executing
publish-plan:
    cargo xtask publish --plan --verbose

# Run the pre-publish checks without uploading anything
publish-dry:
    cargo xtask publish --dry-run

# There is no local upload recipe: the release workflow publishes the crates.
# See RELEASE.md for the process and for resuming a stopped publication.

# Validate packaging contents for all publishable crates
package-check:
    cargo xtask publish --dry-run

# Build all crates
build:
    cargo build --all-features

# Build in release mode
build-release:
    cargo build --release --all-features

# Run all tests
test:
    cargo test --all-features --verbose

# Run clippy with strict warnings
lint:
    cargo clippy --all-features -- -D warnings

# Format code
fmt:
    cargo fmt-fix

# Check formatting without modifying
fmt-check:
    cargo fmt-check

# Run all checks (fmt, lint, test)
check: fmt-check lint test

# Configure git to use project hooks
setup:
    git config core.hooksPath .githooks

# Run pre-merge quality gate
gate:
    cargo xtask gate

# Run gate in check-only mode (no file modifications)
gate-check:
    cargo xtask gate --check

# Auto-fix lint issues (fmt + clippy --fix) then verify
lint-fix:
    cargo xtask lint-fix

# Verify lint without modifying files
lint-check:
    cargo xtask lint-fix --check
