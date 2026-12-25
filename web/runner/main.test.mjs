import assert from "node:assert/strict";
import test from "node:test";

function createMemoryStorage(initial = {}) {
    const values = new Map(Object.entries(initial));

    return {
        getItem(key) {
            return values.has(key) ? values.get(key) : null;
        },
        removeItem(key) {
            values.delete(key);
        },
        setItem(key, value) {
            values.set(key, String(value));
        },
    };
}

class FakeElement {
    constructor(tagName = "div", value = "") {
        this.tagName = tagName.toUpperCase();
        this.children = [];
        this.className = "";
        this.dataset = {};
        this.disabled = false;
        this.files = [];
        this.hidden = false;
        this.max = 1;
        this.options = [];
        this.textContent = "";
        this.value = value;
        this.listeners = new Map();
    }

    addEventListener(type, handler) {
        const listeners = this.listeners.get(type) ?? [];
        listeners.push(handler);
        this.listeners.set(type, listeners);
    }

    append(...children) {
        this.children.push(...children);
    }

    prepend(...children) {
        this.children.unshift(...children);
    }

    replaceChildren(...children) {
        this.children = [...children];
    }

    removeAttribute(name) {
        if (name === "value") {
            this.value = "";
        }
    }

    click() {
        const listeners = this.listeners.get("click") ?? [];
        this.lastClickPromise = Promise.all(
            listeners.map((listener) => listener({ target: this }))
        );
        return this.lastClickPromise;
    }

    dispatchEvent(event) {
        const type = typeof event === "string" ? event : event.type;
        const listeners = this.listeners.get(type) ?? [];
        this.lastEventPromise = Promise.all(
            listeners.map((listener) => listener({ target: this, type }))
        );
        return this.lastEventPromise;
    }
}

class FakeWorker {
    static instances = [];

    constructor(url, options = {}) {
        this.url = url;
        this.options = options;
        this.listeners = new Map();
        this.messages = [];
        FakeWorker.instances.push(this);
    }

    addEventListener(type, handler) {
        const listeners = this.listeners.get(type) ?? [];
        listeners.push(handler);
        this.listeners.set(type, listeners);
    }

    postMessage(message) {
        this.messages.push(message);
    }

    emit(message) {
        for (const listener of this.listeners.get("message") ?? []) {
            listener({ data: message });
        }
    }
}

function createDocumentHarness() {
    const defaults = new Map([
        ["[data-repo]", "EffortlessMetrics/tokmd"],
        ["[data-ref]", "main"],
        ["[data-token]", ""],
        ["[data-auth-state]", ""],
        ["[data-mode]", "lang"],
        ["[data-args]", ""],
        ["[data-local-files]", ""],
        ["[data-local-directory]", ""],
        ["[data-zip-archive]", ""],
        ["[data-load-local]", ""],
        ["[data-load-zip]", ""],
        ["[data-load-repo]", ""],
        ["[data-retry-load]", ""],
        ["[data-cancel-load]", ""],
        ["[data-run]", ""],
        ["[data-cancel]", ""],
        ["[data-download]", ""],
        ["[data-load-status]", ""],
        ["[data-run-status]", ""],
        ["[data-worker-capabilities]", ""],
        ["[data-repo-capabilities]", ""],
        ["[data-ingest-summary]", ""],
        ["[data-load-progress-panel]", ""],
        ["[data-load-progress]", ""],
        ["[data-load-progress-text]", ""],
        ["[data-run-progress-panel]", ""],
        ["[data-run-progress]", ""],
        ["[data-run-progress-text]", ""],
        ["[data-result]", "waiting for first result..."],
        ["[data-log]", ""],
        ["[data-clear-token]", ""],
    ]);
    const elements = new Map(
        [...defaults].map(([selector, value]) => [selector, new FakeElement("div", value)])
    );

    elements.get("[data-load-progress-panel]").hidden = true;
    elements.get("[data-run-progress-panel]").hidden = true;
    elements.get("[data-retry-load]").disabled = true;
    elements.get("[data-cancel-load]").disabled = true;
    elements.get("[data-cancel]").disabled = true;
    elements.get("[data-download]").disabled = true;

    const modeInput = elements.get("[data-mode]");
    modeInput.tagName = "SELECT";
    modeInput.options = ["lang", "module", "export", "analyze"].map((value) => {
        const option = new FakeElement("option", value);
        option.value = value;
        return option;
    });

    return {
        document: {
            querySelector(selector) {
                const element = elements.get(selector);
                if (!element) {
                    throw new Error(`unexpected selector ${selector}`);
                }
                return element;
            },
            createElement(tagName) {
                return new FakeElement(tagName);
            },
        },
        element(selector) {
            return elements.get(selector);
        },
    };
}

function collectText(element) {
    return [
        element.textContent,
        ...element.children.map((child) => collectText(child)),
    ].join("\n");
}

function installBrowserHarness(t, { fetchImpl, storage }) {
    const harness = createDocumentHarness();
    const originalDocument = globalThis.document;
    const originalWindow = globalThis.window;
    const originalWorker = globalThis.Worker;
    const originalFetch = globalThis.fetch;
    const originalSessionStorage = globalThis.sessionStorage;
    const originalCreateObjectUrl = URL.createObjectURL;
    const originalRevokeObjectUrl = URL.revokeObjectURL;

    FakeWorker.instances = [];
    globalThis.document = harness.document;
    globalThis.window = {
        addEventListener() {},
    };
    globalThis.Worker = FakeWorker;
    globalThis.fetch = fetchImpl;
    globalThis.sessionStorage = storage;
    URL.createObjectURL = () => "blob:tokmd-browser-runner-test";
    URL.revokeObjectURL = () => {};

    t.after(() => {
        globalThis.document = originalDocument;
        globalThis.window = originalWindow;
        globalThis.Worker = originalWorker;
        globalThis.fetch = originalFetch;
        globalThis.sessionStorage = originalSessionStorage;
        URL.createObjectURL = originalCreateObjectUrl;
        URL.revokeObjectURL = originalRevokeObjectUrl;
    });

    return harness;
}

function jsonResponse(value, init = {}) {
    return new Response(JSON.stringify(value), {
        status: init.status ?? 200,
        headers: {
            "content-type": "application/json",
            ...(init.headers ?? {}),
        },
    });
}

function textResponse(value) {
    return new Response(value, {
        status: 200,
        headers: {
            "content-type": "text/plain; charset=utf-8",
        },
    });
}

test("main page wires token state, retryable repo loads, cache display, and result preservation", async (t) => {
    const fetchCalls = [];
    let treeAttempts = 0;
    const storage = createMemoryStorage({
        "tokmd.githubToken": "  test-token-saved  ",
    });
    const harness = installBrowserHarness(t, {
        storage,
        fetchImpl: async (url, options = {}) => {
            fetchCalls.push({
                url,
                authorization: options.headers?.Authorization ?? null,
            });

            if (url.includes("/git/trees/")) {
                treeAttempts += 1;
                if (treeAttempts === 1) {
                    return jsonResponse(
                        { message: "You have exceeded a secondary rate limit." },
                        {
                            status: 429,
                            headers: {
                                "retry-after": "12",
                            },
                        }
                    );
                }

                return jsonResponse({
                    tree: [{ path: "README.md", size: 32, type: "blob" }],
                });
            }

            if (url.includes("/contents/README.md")) {
                return textResponse("# tokmd\n");
            }

            throw new Error(`unexpected fetch url: ${url}`);
        },
    });

    await import(`./main.js?smoke=${Date.now()}`);
    const worker = FakeWorker.instances[0];

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "module", "export", "analyze"],
            analyzePresets: ["receipt", "estimate"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: false,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    const tokenInput = harness.element("[data-token]");
    const authState = harness.element("[data-auth-state]");
    const clearTokenButton = harness.element("[data-clear-token]");
    const runButton = harness.element("[data-run]");
    const loadRepoButton = harness.element("[data-load-repo]");
    const retryLoadButton = harness.element("[data-retry-load]");
    const resultOutput = harness.element("[data-result]");
    const repoCapabilitiesOutput = harness.element("[data-repo-capabilities]");
    const loadStatusOutput = harness.element("[data-load-status]");
    const runStatusOutput = harness.element("[data-run-status]");
    const loadProgressPanel = harness.element("[data-load-progress-panel]");
    const loadProgressText = harness.element("[data-load-progress-text]");
    const runProgressPanel = harness.element("[data-run-progress-panel]");
    const runProgressText = harness.element("[data-run-progress-text]");
    const logOutput = harness.element("[data-log]");

    assert.equal(tokenInput.value, "test-token-saved");
    assert.equal(authState.textContent, "authenticated");
    assert.equal(clearTokenButton.disabled, false);
    assert.match(harness.element("[data-worker-capabilities]").textContent, /downloads: yes/);

    await runButton.click();
    const runMessage = worker.messages.at(-1);
    assert.equal(runMessage.type, "run");
    assert.equal(runProgressPanel.hidden, false);
    assert.match(runProgressText.textContent, /sent run-1/);
    worker.emit({
        type: "progress",
        requestId: "stale-run",
        phase: "analyze",
        message: "stale worker progress",
    });
    assert.doesNotMatch(runProgressText.textContent, /stale/);
    worker.emit({
        type: "progress",
        requestId: runMessage.requestId,
        phase: "start",
        mode: "lang",
        message: "Starting lang run",
    });
    assert.match(runProgressText.textContent, /Starting lang run/);
    worker.emit({
        type: "progress",
        requestId: runMessage.requestId,
        phase: "fetch",
        mode: "lang",
        message: "Fetching in-memory inputs",
    });
    assert.match(runProgressText.textContent, /Fetching in-memory inputs/);
    worker.emit({
        type: "result",
        requestId: runMessage.requestId,
        data: {
            mode: "lang",
            total: { files: 1 },
        },
    });
    const resultBeforeRepoError = resultOutput.textContent;
    assert.match(resultBeforeRepoError, /"mode": "lang"/);
    assert.match(runProgressText.textContent, /completed run-1/);

    await runButton.click();
    const secondRunMessage = worker.messages.at(-1);
    assert.equal(secondRunMessage.type, "run");
    assert.equal(secondRunMessage.requestId, "run-2");
    assert.match(runProgressText.textContent, /sent run-2/);

    worker.emit({
        type: "result",
        requestId: runMessage.requestId,
        data: {
            mode: "export",
            stale: true,
        },
    });
    assert.equal(resultOutput.textContent, resultBeforeRepoError);
    assert.match(runProgressText.textContent, /sent run-2/);
    assert.match(runStatusOutput.textContent, /sent run-2/);

    worker.emit({
        type: "error",
        requestId: runMessage.requestId,
        error: {
            code: "stale_worker_error",
            message: "stale worker terminal error",
        },
    });
    assert.equal(resultOutput.textContent, resultBeforeRepoError);
    assert.match(runProgressText.textContent, /sent run-2/);
    assert.doesNotMatch(runStatusOutput.textContent, /stale worker terminal error/);

    worker.emit({
        type: "result",
        requestId: secondRunMessage.requestId,
        data: {
            mode: "lang",
            total: { files: 2 },
        },
    });
    const secondResultBeforeRepoError = resultOutput.textContent;
    assert.match(secondResultBeforeRepoError, /"files": 2/);
    assert.match(runProgressText.textContent, /completed run-2/);

    await loadRepoButton.click();

    assert.equal(fetchCalls.length, 1);
    assert.equal(fetchCalls[0].authorization, "token test-token-saved");
    assert.equal(retryLoadButton.disabled, false);
    assert.equal(loadProgressPanel.hidden, false);
    assert.match(loadProgressText.textContent, /Retry after 12s/);
    assert.match(loadStatusOutput.textContent, /repo load failed:/);
    assert.equal(resultOutput.textContent, secondResultBeforeRepoError);
    assert.doesNotMatch(collectText(logOutput), /test-token-saved/);

    await retryLoadButton.click();
    await loadRepoButton.lastClickPromise;

    assert.equal(fetchCalls.length, 3);
    assert.equal(retryLoadButton.disabled, true);
    assert.match(loadStatusOutput.textContent, /loaded 1 file\(s\)/);
    assert.match(repoCapabilitiesOutput.textContent, /lastAuthMode: token/);
    assert.match(repoCapabilitiesOutput.textContent, /lastCache: memory miss/);
    assert.match(harness.element("[data-args]").value, /README\.md/);
    assert.equal(resultOutput.textContent, secondResultBeforeRepoError);

    await loadRepoButton.click();

    assert.equal(fetchCalls.length, 3);
    assert.match(repoCapabilitiesOutput.textContent, /lastCache: memory hit/);
    assert.equal(resultOutput.textContent, secondResultBeforeRepoError);

    await clearTokenButton.click();

    assert.equal(tokenInput.value, "");
    assert.equal(storage.getItem("tokmd.githubToken"), null);
    assert.equal(authState.textContent, "anonymous");
    assert.equal(clearTokenButton.disabled, true);
});

test("main page marks rejected GitHub tokens without exposing token text", async (t) => {
    const fetchCalls = [];
    let responseStatus = 401;
    let responseMessage = "Bad credentials";
    const storage = createMemoryStorage({
        "tokmd.githubToken": "  test-token-rejected  ",
    });
    const harness = installBrowserHarness(t, {
        storage,
        fetchImpl: async (url, options = {}) => {
            fetchCalls.push({
                url,
                authorization: options.headers?.Authorization ?? null,
            });

            if (url.includes("/git/trees/")) {
                return jsonResponse(
                    { message: responseMessage },
                    {
                        status: responseStatus,
                    }
                );
            }

            throw new Error(`unexpected fetch url: ${url}`);
        },
    });

    await import(`./main.js?authRejected=${Date.now()}`);

    const tokenInput = harness.element("[data-token]");
    const authState = harness.element("[data-auth-state]");
    const clearTokenButton = harness.element("[data-clear-token]");
    const loadRepoButton = harness.element("[data-load-repo]");
    const retryLoadButton = harness.element("[data-retry-load]");
    const loadStatusOutput = harness.element("[data-load-status]");
    const ingestSummaryOutput = harness.element("[data-ingest-summary]");
    const logOutput = harness.element("[data-log]");

    assert.equal(tokenInput.value, "test-token-rejected");
    assert.equal(authState.textContent, "authenticated");
    assert.equal(authState.dataset.tone, "success");

    await loadRepoButton.click();

    assert.equal(fetchCalls.length, 1);
    assert.equal(fetchCalls[0].authorization, "token test-token-rejected");
    assert.equal(authState.textContent, "token rejected");
    assert.equal(authState.dataset.tone, "error");
    assert.equal(clearTokenButton.disabled, false);
    assert.equal(retryLoadButton.disabled, true);
    assert.match(loadStatusOutput.textContent, /GitHub rejected the supplied token/);
    assert.match(collectText(ingestSummaryOutput), /Update or clear the GitHub token/);
    assert.doesNotMatch(collectText(logOutput), /test-token-rejected/);

    responseStatus = 404;
    responseMessage = "Not Found";
    await loadRepoButton.click();

    assert.equal(fetchCalls.length, 2);
    assert.equal(fetchCalls[1].authorization, "token test-token-rejected");
    assert.equal(authState.textContent, "check token/repo");
    assert.equal(authState.dataset.tone, "error");
    assert.match(loadStatusOutput.textContent, /not found for the supplied token/);
    assert.doesNotMatch(collectText(logOutput), /test-token-rejected/);

    await clearTokenButton.click();

    assert.equal(tokenInput.value, "");
    assert.equal(storage.getItem("tokmd.githubToken"), null);
    assert.equal(authState.textContent, "anonymous");
    assert.equal(authState.dataset.tone, "neutral");
});

test("main page loads local files into worker args without GitHub fetch", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async () => {
            throw new Error("GitHub fetch should not run for local files");
        },
    });

    await import(`./main.js?localFiles=${Date.now()}`);
    const worker = FakeWorker.instances[0];

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "module", "export", "analyze"],
            analyzePresets: ["receipt", "estimate"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: false,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    const runButton = harness.element("[data-run]");
    const resultOutput = harness.element("[data-result]");
    const localFilesInput = harness.element("[data-local-files]");
    const loadLocalButton = harness.element("[data-load-local]");
    const loadStatusOutput = harness.element("[data-load-status]");
    const loadProgressText = harness.element("[data-load-progress-text]");
    const repoCapabilitiesOutput = harness.element("[data-repo-capabilities]");
    const logOutput = harness.element("[data-log]");

    await runButton.click();
    const runMessage = worker.messages.at(-1);
    worker.emit({
        type: "result",
        requestId: runMessage.requestId,
        data: {
            mode: "lang",
            total: { files: 1 },
        },
    });
    const resultBeforeLocalLoad = resultOutput.textContent;

    localFilesInput.files = [
        {
            name: "lib.rs",
            size: 20,
            async text() {
                return "pub fn local() {}\n";
            },
        },
        {
            name: "readme.md",
            webkitRelativePath: "docs\\readme.md",
            size: 26,
            async text() {
                return "super-secret-local-text\n";
            },
        },
    ];

    await loadLocalButton.click();

    const args = JSON.parse(harness.element("[data-args]").value);
    assert.deepEqual(
        args.inputs.map((input) => input.path),
        ["docs/readme.md", "lib.rs"]
    );
    assert.equal(args.inputs[0].text, "super-secret-local-text\n");
    assert.equal(args.inputs[1].text, "pub fn local() {}\n");
    assert.match(loadStatusOutput.textContent, /loaded 2 local file\(s\)/);
    assert.match(loadProgressText.textContent, /Loaded 2 local file\(s\)/);
    assert.match(repoCapabilitiesOutput.textContent, /localFiles: yes/);
    assert.match(repoCapabilitiesOutput.textContent, /lastAuthMode: local/);
    assert.match(repoCapabilitiesOutput.textContent, /lastCache: none/);
    assert.equal(resultOutput.textContent, resultBeforeLocalLoad);

    await runButton.click();
    assert.deepEqual(worker.messages.at(-1).args, args);
    assert.match(logOutput.children[0].textContent, /"count": 2/);
    assert.doesNotMatch(collectText(logOutput), /super-secret-local-text/);
});

test("main page constrains mode controls to worker capabilities", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async () => {
            throw new Error("fetch should not be called");
        },
    });

    await import(`./main.js?modeCapabilities=${Date.now()}`);
    const worker = FakeWorker.instances[0];
    const modeInput = harness.element("[data-mode]");
    const runButton = harness.element("[data-run]");
    const argsInput = harness.element("[data-args]");

    modeInput.value = "module";

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "analyze"],
            analyzePresets: ["receipt"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: false,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    assert.equal(modeInput.value, "lang");
    assert.equal(runButton.disabled, false);
    assert.equal(modeInput.options.find((option) => option.value === "lang").disabled, false);
    assert.equal(modeInput.options.find((option) => option.value === "module").disabled, true);
    assert.equal(modeInput.options.find((option) => option.value === "export").disabled, true);
    assert.equal(modeInput.options.find((option) => option.value === "analyze").disabled, false);

    modeInput.value = "analyze";
    await modeInput.dispatchEvent({ type: "change" });

    assert.match(argsInput.value, /"preset": "receipt"/);

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["analyze"],
            analyzePresets: [],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: false,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    assert.equal(runButton.disabled, true);
    assert.equal(modeInput.options.find((option) => option.value === "analyze").disabled, true);
});

test("ready capabilities enable archive controls", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async () => {
            throw new Error("fetch should not run");
        },
    });

    await import(`./main.js?zipControls=${Date.now()}`);

    const worker = FakeWorker.instances[0];
    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "module", "export", "analyze"],
            analyzePresets: ["receipt", "estimate"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: true,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    assert.equal(harness.element("[data-zip-archive]").disabled, false);
    assert.equal(harness.element("[data-load-zip]").disabled, false);
});

test("repo load uses the loaded wasm analyze preset fallback", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async (url) => {
            if (url.includes("/git/trees/")) {
                return jsonResponse({
                    tree: [{ path: "src/lib.rs", size: 32, type: "blob" }],
                });
            }

            if (url.includes("/contents/src/lib.rs")) {
                return textResponse("pub fn alpha() -> usize { 1 }\n");
            }

            throw new Error(`unexpected fetch url: ${url}`);
        },
    });

    await import(`./main.js?analyzePresetFallback=${Date.now()}`);
    const worker = FakeWorker.instances[0];
    const argsInput = harness.element("[data-args]");
    const loadRepoButton = harness.element("[data-load-repo]");
    const modeInput = harness.element("[data-mode]");

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["analyze"],
            analyzePresets: ["receipt"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: false,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    assert.equal(modeInput.value, "analyze");
    argsInput.value = JSON.stringify({ inputs: [] }, null, 2);

    await loadRepoButton.click();

    assert.match(argsInput.value, /"preset": "receipt"/);
    assert.doesNotMatch(argsInput.value, /"preset": "estimate"/);
    assert.match(argsInput.value, /src\/lib\.rs/);
});

test("mode changes keep loaded inputs instead of restoring the sample", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async (url) => {
            if (url.includes("/empty-repo/git/trees/")) {
                return jsonResponse({ tree: [] });
            }

            if (url.includes("/image-repo/git/trees/")) {
                return jsonResponse({
                    tree: [{ path: "image.png", size: 32, type: "blob" }],
                });
            }

            if (url.includes("/git/trees/")) {
                return jsonResponse({
                    tree: [{ path: "src/repo.rs", size: 18, type: "blob" }],
                });
            }

            if (url.includes("/contents/src/repo.rs")) {
                return textResponse("pub fn repo() {}\n");
            }

            throw new Error(`unexpected fetch url: ${url}`);
        },
    });

    await import(`./main.js?modeKeepsInputs=${Date.now()}`);
    const worker = FakeWorker.instances[0];
    const modeInput = harness.element("[data-mode]");
    const argsInput = harness.element("[data-args]");
    const runButton = harness.element("[data-run]");
    const ready = {
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "module", "export", "analyze"],
            analyzePresets: ["receipt", "estimate"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: true,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    };
    const runInMode = async (mode) => {
        modeInput.value = mode;
        await modeInput.dispatchEvent({ type: "change" });
        await runButton.click();
        return worker.messages.at(-1);
    };

    worker.emit(ready);

    const sampleRun = await runInMode("module");
    assert.deepEqual(
        sampleRun.args.inputs.map((input) => input.path),
        ["src/lib.rs", "tests/basic.py"]
    );

    modeInput.value = "lang";
    await modeInput.dispatchEvent({ type: "change" });
    argsInput.value = JSON.stringify({
        scan: { inputs: [{ path: "old.rs", text: "old" }] },
        files: false,
    });
    harness.element("[data-local-files]").files = [
        {
            name: "local.rs",
            size: 18,
            async text() {
                return "pub fn local() {}\n";
            },
        },
    ];
    await harness.element("[data-load-local]").click();

    const localInputs = [{ path: "local.rs", text: "pub fn local() {}\n" }];
    await runButton.click();
    assert.deepEqual(worker.messages.at(-1).args, {
        scan: { inputs: localInputs },
        files: false,
    });
    const log = harness.element("[data-log]");
    assert.match(log.children[0].textContent, /"count": 1/);
    assert.doesNotMatch(collectText(log), /pub fn local/);

    // A failed replacement must not relabel the inputs that the next run uses.
    harness.element("[data-repo]").value = "EffortlessMetrics/empty-repo";
    await harness.element("[data-load-repo]").click();
    assert.equal(harness.element("[data-load-status]").dataset.tone, "error");
    const summary = collectText(harness.element("[data-ingest-summary]"));
    assert.match(summary, /No browser-safe text/);
    assert.match(summary, /local files/);
    assert.match(summary, /Loaded Files\s+1/);

    for (const [mode, options] of [
        ["export", {}],
        ["analyze", { preset: "estimate" }],
        ["module", {}],
        ["lang", { files: true }],
    ]) {
        const message = await runInMode(mode);
        assert.equal(message.mode, mode);
        assert.deepEqual(message.args, { inputs: localInputs, ...options });
    }

    // The worker can also force a mode change when it stops advertising a mode.
    worker.emit({ ...ready, capabilities: { ...ready.capabilities, modes: ["export"] } });
    assert.equal(modeInput.value, "export");
    assert.deepEqual(JSON.parse(argsInput.value), { inputs: localInputs });
    worker.emit(ready);

    argsInput.value = JSON.stringify({ scan: { inputs: localInputs } });
    harness.element("[data-repo]").value = "EffortlessMetrics/mode-change";
    await harness.element("[data-load-repo]").click();
    await runButton.click();
    const repoInputs = [{ path: "src/repo.rs", text: "pub fn repo() {}\n" }];
    assert.deepEqual(worker.messages.at(-1).args, { scan: { inputs: repoInputs } });

    const repoRun = await runInMode("analyze");
    assert.deepEqual(repoRun.args, {
        inputs: repoInputs,
        preset: "estimate",
    });
    assert.doesNotMatch(collectText(log), /pub fn (?:repo|local)/);

    harness.element("[data-zip-archive]").files = [
        {
            name: "source.zip",
            async arrayBuffer() {
                return new Uint8Array([80, 75, 3, 4]).buffer;
            },
        },
    ];
    await harness.element("[data-load-zip]").click();

    const zipRun = await runInMode("export");
    assert.deepEqual(zipRun.args, {});
    assert.equal(zipRun.archiveBytes.byteLength, 4);

    harness.element("[data-repo]").value = "EffortlessMetrics/image-repo";
    await harness.element("[data-load-repo]").click();
    const zipSummary = collectText(harness.element("[data-ingest-summary]"));
    assert.match(zipSummary, /No browser-safe text/);
    assert.match(zipSummary, /source\.zip/);
    const retained = await runInMode("module");
    assert.equal(retained.mode, "module");
    assert.deepEqual(retained.archiveBytes, zipRun.archiveBytes);
});

test("ZIP runs log only the size and allow switching back to local files", async (t) => {
    const harness = installBrowserHarness(t, {
        storage: createMemoryStorage(),
        fetchImpl: async () => {
            throw new Error("fetch should not run");
        },
    });

    await import(`./main.js?zipRunLog=${Date.now()}`);
    const worker = FakeWorker.instances[0];

    worker.emit({
        type: "ready",
        protocolVersion: 2,
        capabilities: {
            modes: ["lang", "module", "export", "analyze"],
            analyzePresets: ["receipt", "estimate"],
            wasm: true,
            downloads: true,
            progress: true,
            cancel: false,
            zipball: true,
        },
        engine: {
            version: "test",
            schemaVersion: 2,
            analysisSchemaVersion: 9,
        },
    });

    const archiveBytes = new Uint8Array(100_000).fill(7);
    const zipSelection = [
        {
            name: "source.zip",
            async arrayBuffer() {
                return archiveBytes.buffer;
            },
        },
    ];
    harness.element("[data-zip-archive]").files = zipSelection;
    await harness.element("[data-load-zip]").click();
    await harness.element("[data-run]").click();

    const message = worker.messages.at(-1);
    assert.equal(message.type, "run");
    assert.ok(message.archiveBytes instanceof Uint8Array);
    assert.equal(message.archiveBytes.byteLength, archiveBytes.byteLength);

    const runLog = harness.element("[data-log]").children[0].textContent;
    assert.match(runLog, /^main -> worker\n/);
    assert.ok(runLog.length < 1_000, `run log has ${runLog.length} characters`);
    assert.deepEqual(JSON.parse(runLog.slice(runLog.indexOf("\n"))), {
        type: "run",
        requestId: "run-1",
        mode: "lang",
        args: { lang: { files: true } },
        archiveBytes: { byteLength: 100_000 },
    });

    // In lang mode ZIP options are nested, but in-memory options are flat.
    harness.element("[data-local-files]").files = [
        {
            name: "next.rs",
            async text() {
                return "fn next() {}";
            },
        },
    ];
    await harness.element("[data-load-local]").click();
    await harness.element("[data-run]").click();
    assert.equal(worker.messages.length, 2);
    assert.deepEqual(worker.messages.at(-1), {
        type: "run",
        requestId: "run-2",
        mode: "lang",
        args: { files: true, inputs: [{ path: "next.rs", text: "fn next() {}" }] },
    });

    // The ZIP parser uses the nested object exclusively when both forms exist.
    harness.element("[data-zip-archive]").files = zipSelection;
    await harness.element("[data-load-zip]").click();
    harness.element("[data-args]").value = JSON.stringify({ lang: {}, files: true });
    await harness.element("[data-load-local]").click();
    await harness.element("[data-run]").click();
    assert.equal(worker.messages.length, 3);
    assert.deepEqual(worker.messages.at(-1).args, {
        files: false,
        inputs: [{ path: "next.rs", text: "fn next() {}" }],
    });
});
