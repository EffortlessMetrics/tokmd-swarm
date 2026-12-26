# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Tool clients pinned to version 1 should check `TOOL_SCHEMA_VERSION = 2`
  and the [migration notes](docs/SCHEMA.md#tool-schema-tool_schema_version)
  before regenerating their bindings.
- `context` accounts for the rendered size of full files when packing a prompt.
- `diff` preserves the identity of explicitly selected language receipts.
- Development commands honor the committed Cargo lockfile. Contributors can
  record release notes with `cargo change` and check staged files with
  `cargo precommit`.
