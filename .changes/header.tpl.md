# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Clients pinned to tool schema v1 or v2 should check `TOOL_SCHEMA_VERSION = 3`
  and the [migration notes](docs/SCHEMA.md#tool-schema-tool_schema_version)
  before regenerating their bindings.
- `context` budgets full files using their estimated source tokens. File headers
  can raise the final estimate above the budget. Run
  `tokmd context --output-dir DIR` and check `bundle_audit.tokens_est` in
  `DIR/receipt.json`.
- `diff` reads a selected language report named `receipt.json` even when a
  different `lang.json` sits beside it.
- Development commands honor the committed Cargo lockfile. Contributors can
  record release notes with `cargo change` and check staged files with
  `cargo precommit`.
