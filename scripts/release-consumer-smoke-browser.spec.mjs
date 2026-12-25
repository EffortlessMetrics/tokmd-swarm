import { test, expect } from "@playwright/test";
import { readFileSync } from "node:fs";

const baseUrl = process.env.BASE_URL;
const zipPath = process.env.ZIP_PATH;
const expectedVersion = process.env.EXPECTED_VERSION;
const fixturePaths = ["README.md", "src/lib.rs"];
const consoleErrorsByPage = new WeakMap();

test.setTimeout(300_000);

test.beforeEach(async ({ page }) => {
    const consoleErrors = [];
    consoleErrorsByPage.set(page, consoleErrors);
    page.on("console", (message) => {
        if (message.type() === "error") {
            consoleErrors.push(message.text());
        }
    });
    page.on("pageerror", (error) => consoleErrors.push(error.message));
});

test.afterEach(async ({ page }, testInfo) => {
    const consoleErrors = consoleErrorsByPage.get(page) ?? [];
    if (consoleErrors.length > 0) {
        await testInfo.attach("browser-console-errors", {
            body: consoleErrors.join("\n"),
            contentType: "text/plain",
        });
    }
    expect(consoleErrors).toEqual([]);
});

async function runMode(page, mode, { args = null, paths = fixturePaths, selectMode = true } = {}) {
    const modeInput = page.locator("[data-mode]");
    const resultOutput = page.locator("[data-result]");
    if (selectMode) {
        await modeInput.selectOption(mode);
    }
    expect(await modeInput.inputValue()).toBe(mode);
    if (args !== null) {
        await page.locator("[data-args]").fill(JSON.stringify(args));
    }
    const previous = await resultOutput.textContent();
    await resultOutput.evaluate((element) => {
        element.textContent = "";
    });
    await page.locator("[data-run]").click();
    await expect
        .poll(async () => {
            const value = await resultOutput.textContent();
            return value && value !== previous ? value : "";
        }, { timeout: 30_000 })
        .not.toBe("");
    const text = await resultOutput.textContent();
    const result = JSON.parse(text);
    expect(result).toMatchObject({
        mode: mode === "analyze" ? "analysis" : mode,
        tool: { name: "tokmd", version: expectedVersion },
    });
    expect(result).not.toHaveProperty("error");
    if (mode !== "analyze") {
        expect(result.status).toBe("complete");
        expect(result.warnings).toEqual([]);
        expect([...result.scan.paths].sort()).toEqual(paths);
    }
    return result;
}

test("released archive-enabled WASM supports browser ZIP workflows", async ({ page }) => {
    if (!baseUrl || !zipPath || !expectedVersion) {
        throw new Error("BASE_URL, ZIP_PATH, and EXPECTED_VERSION are required");
    }

    await page.goto(baseUrl, { waitUntil: "networkidle" });
    const workerCapabilities = page.locator("[data-worker-capabilities]");
    await expect(workerCapabilities).toContainText(expectedVersion);
    await expect(workerCapabilities).toContainText("zipball: yes");

    await page.locator("[data-zip-archive]").setInputFiles(zipPath);
    await expect(page.locator("[data-load-zip]")).toBeEnabled();
    await page.locator("[data-load-zip]").click();
    await expect(page.locator("[data-load-status]")).toContainText(/loaded/i, { timeout: 30_000 });

    // These are the two files written by the release-consumer-smoke ZIP step.
    const lang = await runMode(page, "lang");
    expect(lang.rows).toContainEqual(expect.objectContaining({ lang: "Rust", code: 1, files: 1 }));

    const modules = await runMode(page, "module");
    const totals = { files: 2, lines: 2, code: 1 };
    expect(modules.total).toMatchObject(totals);
    expect(modules.rows).toHaveLength(2);
    expect(modules.rows).toEqual(expect.arrayContaining([
        expect.objectContaining({ module: "src", files: 1, lines: 1, code: 1 }),
        expect.objectContaining({ module: "(root)", files: 1, lines: 1, code: 0 }),
    ]));

    const files = await runMode(page, "export");
    expect(files.rows).toHaveLength(2);
    expect(files.rows).toEqual(expect.arrayContaining([
        expect.objectContaining({ kind: "parent", path: "src/lib.rs", lang: "Rust", code: 1 }),
        expect.objectContaining({ kind: "parent", path: "README.md", lang: "Markdown", comments: 1 }),
    ]));

    const analysis = await runMode(page, "analyze", { args: { preset: "receipt" } });
    expect([...analysis.source.inputs].sort()).toEqual(fixturePaths);
    expect(analysis.args.preset).toBe("receipt");
    expect(analysis.derived.totals).toMatchObject(totals);
    // In-memory ZIPs have no host root for these two classes of enrichment.
    expect(analysis.status).toBe("partial");
    expect(analysis.warnings).toHaveLength(2);
    expect(analysis.warnings).toEqual(expect.arrayContaining([
        expect.stringContaining("skipping file-backed enrichers"),
        expect.stringContaining("skipping git-backed enrichers"),
    ]));

    const downloadPromise = page.waitForEvent("download");
    await page.locator("[data-download]").click();
    const download = await downloadPromise;
    expect(await download.failure()).toBeNull();
    const downloadPath = await download.path();
    expect(downloadPath).toBeTruthy();
    expect(download.suggestedFilename()).toBe("tokmd-analysis-receipt.json");
    expect(JSON.parse(readFileSync(downloadPath, "utf-8"))).toEqual(analysis);

    // Load local files while lang has archive arguments. Reselecting lang
    // would reset the arguments and mask an invalid immediate run.
    await page.locator("[data-mode]").selectOption("lang");
    const name = "local-only.rs";
    await page.locator("[data-local-files]").setInputFiles({
        name,
        mimeType: "text/plain",
        buffer: Buffer.from("fn local_only() {}\n"),
    });
    await page.locator("[data-load-local]").click();
    await expect(page.locator("[data-load-status]")).toContainText("loaded 1 local file");
    const immediate = await runMode(page, "lang", { paths: [name], selectMode: false });
    expect(immediate.with_files).toBe(true);
    expect(immediate.total).toMatchObject({ files: 1, lines: 1, code: 1 });
    const local = await runMode(page, "export", { paths: [name] });
    expect(local.rows).toHaveLength(1);
    expect(local.rows[0]).toMatchObject({
        kind: "parent", path: name, lang: "Rust", lines: 1, code: 1,
    });
});
