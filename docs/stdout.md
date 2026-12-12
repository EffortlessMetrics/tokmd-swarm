# CLI stdout contract

A command checks every write and explicitly flushes before returning success
or a verdict. A failed write or flush returns exit 1 with the artifact name,
`stdout` and the underlying I/O error on stderr. A gate failure or an
unignored path also returns 1, with the verdict on stdout and no transport
diagnostic. Usage errors retain their own exits.

A reader may already have received a prefix on failure. Consume the entire
stream and check the process result before relying on it. Files written before
stdout remain on disk. A successful stdout flush does not guarantee a later
file write will succeed. Progress, warnings and diagnostics use stderr.

## Command inventory

The CLI writers `write`, `line` and `stream` live in `crates/tokmd/src/stdout.rs`.
They send bytes unchanged, append one LF, or run a streaming renderer under
the stdout lock, respectively. Rows below describe success (exit 0) unless
they specify another outcome. A file destination replaces stdout unless the
row says otherwise. All modes of a command use the same transport regardless
of the preset, template, color choice or feature combination.

| Command | Formats or modes | Writer, framing and ordering | Regression tests |
| --- | --- | --- | --- |
| `lang` | md, tsv, json | Default command too. `tokmd-format::print_lang_report` writes table lines or one compact JSON line. | cli_stdout |
| `module` | md, tsv, json | `tokmd-format::print_module_report` writes table lines or one compact JSON line. | cli_stdout |
| `export` | csv, jsonl, json, cyclonedx | `tokmd-format::write_export` emits CSV header and records, JSON lines, one compact document or a pretty SBOM, all LF-delimited. | cli_stdout |
| `analyze` | md, json, jsonld, xml, svg, mermaid, obj, midi, tree, html, --explain | `write` preserves text or binary renderer bytes and catalog lines. `line` terminates a single explanation. Binary output refuses a terminal. Alias `analyse`. | cli_stdout |
| `badge` | SVG | `write` preserves the SVG without a trailing LF. | cli_stdout |
| `init` | --print or file | `tokmd-scan::init_tokeignore` writes template bytes verbatim for --print. File creation and the interactive wizard produce no stdout report. | cli_stdout, cli_init_e2e |
| `completions` | bash, elvish, fish, powershell, zsh | `write` sends the generated script verbatim. Alias `completion`. | cli_stdout |
| `run` | destination notice | `line` announces the directory after creation and before writing any run files. | cli_stdout |
| `diff` | md, json | `write` preserves Markdown including compact and ANSI choices or one compact JSON line. | cli_stdout |
| `context` | list, json, bundle | `write` sends LF-terminated table or pretty JSON. `stream` writes bundle headers and payloads, possibly empty. File or directory output is separate. Log append follows successful delivery. | cli_stdout |
| `check-ignore` | plain, verbose | `write_report` writes decisions and reasons as lines, then returns 0 for all ignored or 1 otherwise. | cli_stdout |
| `tools` | openai, anthropic, jsonschema, clap | `write_output` writes compact or pretty JSON and one LF. | cli_tools_stdout |
| `gate` | text, json | `stream` writes report lines. `write_json_output` terminates pretty JSON with LF. A failed verdict exits 1 after flushing. | cli_stdout, cli_gate_json_stdout |
| `cockpit` | json, md, comment, sections, --sensor-mode | `write` preserves renderer bytes after optional artifacts. Sensor mode always emits JSON after files, with the verdict in the report. | cockpit_integration, cli_stdout |
| `baseline` | file only | No stdout. The baseline goes to disk. | baseline_integration |
| `handoff` | directory only | No stdout. Payloads and manifest go to disk. | handoff_integration |
| `sensor` | json, md | `write` emits pretty JSON or comment Markdown verbatim after writing the sidecar, comment and report files. The verdict stays in the report. | sensor_integration, cli_stdout |
| `syntax` | json | With the ast feature, `line` emits pretty JSON before any syntax failure (exit 1). | cli_syntax_integration, cli_stdout |
| `evidence-packet` | json | `line` emits pretty JSON after the manifest file. Failed status exits 1 after output. | evidence_packet_integration, cli_stdout |
| `packet generate` | json | Generates files then delegates to `evidence-packet`, including its newline and status behavior. | packet_generate_integration |
| `render` | Markdown, all presets | `stream` adds LF only when absent. | render_packets_integration, cli_stdout |

The `tok` alias uses the same entry point. Clap prints help and version with
its own color policy. The entry point checks the print result and flushes.
`--show-config` uses `stream` for a line-oriented report before dispatch.
All three are exercised by `cli_stdout`.

## Verification

Run `cargo test --locked -p tokmd --all-features --test cli_stdout` for
subprocess tests, including pre-closed pipes, a reader that consumes only a
prefix and Linux `/dev/full`. The `stdout` unit tests inject short writes and
flush-only failures. Run `cargo test --locked -p xtask --test stdout_contract`
to check this inventory against Clap and detect raw stdout macros, new stdout
owners and discarded write results in CLI source. The syntax check sees
direct Rust calls, without macro expansion or type inference.
