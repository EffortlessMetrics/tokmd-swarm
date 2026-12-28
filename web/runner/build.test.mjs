import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const { scripts } = JSON.parse(readFileSync(new URL("./package.json", import.meta.url)));

// Exercise the actual command chain without requiring a Rust toolchain in Node tests.
function run(t, script, lockStatus) {
    const cwd = mkdtempSync(join(tmpdir(), "tokmd-wasm-build-"));
    t.after(() => rmSync(cwd, { recursive: true, force: true }));
    for (const [name, status] of [["cargo", lockStatus], ["wasm-pack", 0]]) {
        if (process.platform === "win32") {
            writeFileSync(join(cwd, name + ".cmd"), `@echo ${name} %*\r\n@exit /b ${status}\r\n`);
        } else {
            writeFileSync(join(cwd, name), `#!/bin/sh\necho '${name}' "$@"\nexit ${status}\n`, {
                mode: 0o700,
            });
        }
    }
    const result = spawnSync(script, {
        cwd,
        shell: true,
        env: { PATH: cwd, SystemRoot: process.env.SystemRoot, PATHEXT: ".CMD" },
        encoding: "utf8",
        timeout: 5000,
    });
    assert.ifError(result.error);
    assert.equal(result.status, lockStatus, result.stderr);
    return result.stdout.trim().split(/\r?\n/).map((line) => line.trimEnd());
}

for (const [script, features] of [
    ["build:wasm", "analysis"],
    ["build:wasm:archive-zip", "analysis,archive-zip"],
]) {
    test(`${script} checks the lock before wasm-pack metadata and locks compilation`, (t) => {
        const failed = run(t, scripts[script], 101);
        assert.deepEqual(failed, [
            "cargo tree --locked --manifest-path ../../crates/tokmd-wasm/Cargo.toml --depth 0",
        ]);
        const calls = run(t, scripts[script], 0);
        assert.equal(calls.length, 2);
        assert.equal(calls[0], failed[0]);
        assert.match(calls[1], /^wasm-pack build /);
        assert.ok(calls[1].endsWith(` --features ${features} --locked`));
    });
}
