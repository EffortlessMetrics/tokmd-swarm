// Compile this consumer against both standalone package layouts.
import * as root from "../index.js";
import * as packaged from "../npm/index.js";

async function consume(api: typeof root) {
  const paths = ["src"];
  const options: root.LangOptions = { paths };
  await api.run("lang", options);
  const summary = await api.lang({ paths, config: "none", no_ignore: true });
  const lang: "lang" = summary.mode;
  const code: number = summary.total.code;
  const modules = await api.module({ paths, children: "parents-only" });
  const files = await api.export({ paths, children: "separate" });
  const analysis = await api.analyze({ paths, preset: "estimate" });
  const derived: number | undefined = analysis.derived?.totals.code;
  const change = await api.diff("old", "new");
  const byOptions = await api.diff({ from: "old", to: "new" });
  const delta: number[] = change.diff_rows.map(row => row.delta_code);
  const deltaLines: number = byOptions.totals.delta_lines;
  const pair: string[] = [change.from_source, change.to_source];
  const timestamp: number = change.generated_at_ms;
  await api.cockpit({ base: "main", head: "HEAD", range_mode: "2dot" });
  const inputs: root.InMemoryFile[] = [
    { path: "one.rs", text: "fn one() {}" },
    { path: "two.rs", base64: "Zm4gdHdvKCkge30=" },
  ];
  const memory = await api.lang({ inputs });
  const scanned: string[] = memory.scan.paths;
  await api.module({ inputs });
  await api.export({ inputs });
  await api.analyze({ inputs, preset: "estimate" });
  await api.analyze({ paths, effort_base_ref: "main", effort_head_ref: "HEAD" });

  // @ts-expect-error The Git range must use a supported mode.
  await api.cockpit({ range_mode: "all" });
  // @ts-expect-error Both effort references must be specified together.
  await api.analyze({ paths, effort_base_ref: "main" });
  // @ts-expect-error Neither endpoint is sufficient alone.
  await api.analyze({ paths, effort_head_ref: "HEAD" });
  // @ts-expect-error Choose one source.
  await api.lang({ paths, inputs });
  // @ts-expect-error Every input needs a payload.
  await api.lang({ inputs: [{ path: "one.rs" }] });
  // @ts-expect-error Two payloads for the same file are ambiguous.
  await api.export({ inputs: [{ path: "one.rs", text: "", base64: "" }] });
  // @ts-expect-error Scan metadata does not echo the supplied content.
  memory.scan.inputs;

  // @ts-expect-error Both endpoints are required.
  await api.diff();
  // @ts-expect-error Null cannot provide a comparison.
  await api.diff(null);
  // @ts-expect-error Only language summaries use collapse.
  await api.module({ paths, children: "collapse" });
  // @ts-expect-error Diff receipts use diff_rows.
  change.rows;
  // @ts-expect-error Export receipts have file rows and no aggregate total.
  files.totals;
  return { lang, code, modules, derived, delta, deltaLines, pair, timestamp, scanned };
}

void [consume, root satisfies typeof packaged, packaged satisfies typeof root];
