interface ScanSettings {
  excluded?: string[];
  config?: "auto" | "none";
  hidden?: boolean;
  no_ignore?: boolean;
  no_ignore_parent?: boolean;
  no_ignore_dot?: boolean;
  no_ignore_vcs?: boolean;
  treat_doc_strings_as_comments?: boolean;
}

/** Each relative input path carries exactly one payload. */
export type InMemoryFile = { path: string } & (
  | { text: string; base64?: never }
  | { base64: string; text?: never }
);

type FileScan = ScanSettings & { paths?: string[]; inputs?: never };

// Explicit inputs bypass filesystem exclusions, hidden flags and config lookup.
type MemoryScan = Omit<ScanSettings, "excluded" | "config" | "hidden"> & {
  inputs: InMemoryFile[];
  paths?: never;
  excluded?: never;
  config?: never;
  hidden?: never;
};

/** Omit both sources to scan the working directory. */
export type ScanOptions = FileScan | MemoryScan;

export type LangOptions = ScanOptions & {
  top?: number;
  files?: boolean;
  children?: "collapse" | "separate";
  redact?: "none" | "paths" | "all";
};

type GroupOptions = ScanOptions & {
  module_roots?: string[];
  module_depth?: number;
  children?: "separate" | "parents-only";
  redact?: "none" | "paths" | "all";
};

export type ModuleOptions = GroupOptions & {
  top?: number;
};

export type ExportOptions = GroupOptions & {
  format?: "jsonl" | "json" | "csv" | "cyclonedx";
  min_code?: number;
  max_rows?: number;
  meta?: boolean;
  strip_prefix?: string;
};

type AnalyzeSource =
  | (FileScan & { effort_base_ref: string; effort_head_ref: string })
  | (ScanOptions & { effort_base_ref?: never; effort_head_ref?: never });

/** Integer limits and seeds must be safe JS integers. Use runJson for larger u64 values. */
export type AnalyzeOptions = AnalyzeSource & {
  preset?: "receipt" | "estimate" | "health" | "risk" | "supply" | "architecture"
    | "topics" | "security" | "identity" | "git" | "deep" | "fun";
  window?: number;
  git?: boolean;
  max_files?: number;
  max_bytes?: number;
  max_file_bytes?: number;
  max_commits?: number;
  max_commit_files?: number;
  granularity?: "module" | "file";
  effort_model?: "cocomo81-basic";
  effort_layer?: "headline" | "why" | "full";
  effort_monte_carlo?: boolean;
  effort_mc_iterations?: number;
  effort_mc_seed?: number;
};

export interface DiffOptions {
  from: string;
  to: string;
}

interface Receipt {
  schema_version: number;
  generated_at_ms: number;
  tool: { name: string; version: string };
}

interface ScanReceipt extends Receipt {
  status: "complete" | "partial";
  warnings: string[];
  scan: Required<ScanSettings> & { paths: string[]; excluded_redacted?: boolean };
}

export interface Totals {
  code: number;
  lines: number;
  files: number;
  bytes: number;
  tokens: number;
  avg_lines: number;
}

export interface LangRow extends Totals {
  lang: string;
}

export interface ModuleRow extends Totals {
  module: string;
}

export interface FileRow {
  path: string;
  module: string;
  lang: string;
  kind: "parent" | "child";
  code: number;
  comments: number;
  blanks: number;
  lines: number;
  bytes: number;
  tokens: number;
}

export type ExportRow = FileRow;

export interface LangReceipt extends ScanReceipt {
  mode: "lang";
  args: { format: string; top: number; with_files: boolean; children: "collapse" | "separate" };
  rows: LangRow[];
  total: Totals;
  with_files: boolean;
  children: "collapse" | "separate";
  top: number;
}

interface Grouping {
  module_roots: string[];
  module_depth: number;
  children: "separate" | "parents-only";
}

export interface ModuleReceipt extends ScanReceipt, Grouping {
  mode: "module";
  args: Grouping & { format: string; top: number };
  rows: ModuleRow[];
  total: Totals;
  top: number;
}

export interface ExportReceipt extends ScanReceipt, Grouping {
  mode: "export";
  args: Grouping & {
    format: string;
    min_code: number;
    max_rows: number;
    redact: "none" | "paths" | "all";
    strip_prefix: string | null;
    strip_prefix_redacted?: boolean;
  };
  rows: FileRow[];
}

interface Ratio {
  key: string;
  numerator: number;
  denominator: number;
  ratio: number;
}

export interface DerivedMetrics extends Record<string, unknown> {
  totals: Omit<Totals, "avg_lines"> & { comments: number; blanks: number };
  doc_density: { total: Ratio; by_lang: Ratio[]; by_module: Ratio[] };
  distribution: { count: number; gini: number; mean: number; median: number };
  cocomo: { effort_pm: number; duration_months: number; staff: number } | null;
  todo: { total: number; density_per_kloc: number } | null;
}

export interface AnalyzeReceipt extends Receipt, Record<string, unknown> {
  mode: "analysis";
  status: "complete" | "partial";
  warnings: string[];
  args: {
    preset: string;
    format: string;
    window_tokens: number | null;
    git: boolean | null;
    max_files: number | null;
    max_bytes: number | null;
    max_file_bytes: number | null;
    max_commits: number | null;
    max_commit_files: number | null;
    import_granularity: string;
  };
  source: { inputs: string[]; module_roots: string[]; module_depth: number; children: string };
  derived: DerivedMetrics | null;
}

export interface DiffTotals {
  old_code: number;
  new_code: number;
  delta_code: number;
  old_lines: number;
  new_lines: number;
  delta_lines: number;
  old_files: number;
  new_files: number;
  delta_files: number;
  old_bytes: number;
  new_bytes: number;
  delta_bytes: number;
  old_tokens: number;
  new_tokens: number;
  delta_tokens: number;
}

export interface DiffRow extends DiffTotals {
  lang: string;
}

export interface DiffReceipt extends Receipt {
  mode: "diff";
  from_source: string;
  to_source: string;
  diff_rows: DiffRow[];
  totals: DiffTotals;
}

/**
 * Get the tokmd version string.
 *
 * @returns The version of tokmd (e.g., "1.3.1")
 *
 * @example
 * ```javascript
 * import { version } from '@tokmd/core';
 * console.log(version()); // "1.3.1"
 * ```
 */
export function version(): string;

/**
 * Get the JSON schema version.
 *
 * @returns The current schema version for receipts
 *
 * @example
 * ```javascript
 * import { schemaVersion } from '@tokmd/core';
 * console.log(schemaVersion()); // 2
 * ```
 */
export function schemaVersion(): number;

/**
 * Run a tokmd operation with JSON arguments, returning a JSON string.
 *
 * This is the low-level API that accepts and returns JSON strings.
 * For most use cases, prefer the convenience functions.
 *
 * @param mode - The operation mode ("lang", "module", "export", "analyze", "cockpit", "diff", "version")
 * @param argsJson - JSON string containing the arguments
 * @returns Promise resolving to JSON string containing the result or error
 *
 * @example
 * ```javascript
 * import { runJson } from '@tokmd/core';
 * const result = await runJson("lang", JSON.stringify({ paths: ["."] }));
 * const data = JSON.parse(result);
 * ```
 */
export function runJson(mode: string, argsJson: string): Promise<string>;

/**
 * Run a tokmd operation and return the result as a JavaScript object.
 *
 * @param mode - The operation mode ("lang", "module", "export", "analyze", "cockpit", "diff", "version")
 * @param args - Object containing the arguments
 * @returns Promise resolving to the result object
 * @throws Error if the operation fails
 *
 * @example
 * ```javascript
 * import { run } from '@tokmd/core';
 * const result = await run("lang", { paths: ["."], top: 10 });
 * console.log(result.rows[0].lang);
 * ```
 */
export function run<T extends object>(
  mode: string,
  args: T extends readonly unknown[] | Function ? never : T,
): Promise<Record<string, unknown>>;

/**
 * Scan paths and return a language summary.
 *
 * @param options - Scan options
 * @returns Promise resolving to language receipt
 *
 * @example
 * ```javascript
 * import { lang } from '@tokmd/core';
 * const result = await lang({ paths: ["src"], top: 5 });
 * for (const row of result.rows) {
 *   console.log(`${row.lang}: ${row.code} lines`);
 * }
 * ```
 */
export function lang(options?: LangOptions): Promise<LangReceipt>;

/**
 * Scan paths and return a module summary.
 *
 * @param options - Scan options
 * @returns Promise resolving to module receipt
 *
 * @example
 * ```javascript
 * import { module } from '@tokmd/core';
 * const result = await module({ paths: ["."], module_roots: ["crates"] });
 * ```
 */
declare function module(options?: ModuleOptions): Promise<ModuleReceipt>;
export { module };

/**
 * Scan paths and return file-level export data.
 *
 * @param options - Export options
 * @returns Promise resolving to export receipt
 *
 * @example
 * ```javascript
 * import { export as exportData } from '@tokmd/core';
 * const result = await exportData({ paths: ["src"], min_code: 10 });
 * console.log(`Found ${result.rows.length} files`);
 * ```
 */
declare function exportFn(options?: ExportOptions): Promise<ExportReceipt>;
export { exportFn as export };

/**
 * Run analysis on paths and return derived metrics.
 *
 * @param options - Analysis options
 * @returns Promise resolving to analysis receipt
 *
 * @example
 * ```javascript
 * import { analyze } from '@tokmd/core';
 * const result = await analyze({ paths: ["."], preset: "health" });
 * if (result.derived) {
 *   console.log(`Doc density: ${result.derived.doc_density.total.ratio}`);
 * }
 * ```
 */
export function analyze(options?: AnalyzeOptions): Promise<AnalyzeReceipt>;

/** Git revisions and optional baseline used by the cockpit report. */
export interface CockpitOptions {
  base?: string;
  head?: string;
  range_mode?: "two-dot" | "2dot" | "three-dot" | "3dot";
  baseline?: string;
}

/** Compare revisions in the current Git repository. */
export function cockpit(options?: CockpitOptions): Promise<Record<string, unknown>>;

/**
 * Compare two receipts or paths and return a diff.
 *
 * Backward-compatible call form:
 * `diff(fromPath, toPath)`.
 */
export function diff(fromPath: string, toPath: string): Promise<DiffReceipt>;
/**
 * Preferred call form using an options object.
 *
 * @param options - Diff options
 * @param options.from - Base receipt file or path to scan
 * @param options.to - Target receipt file or path to scan
 * @returns Promise resolving to diff receipt
 *
 * @example
 * ```javascript
 * import { diff } from '@tokmd/core';
 * const result = await diff({ from: "old_receipt.json", to: "new_receipt.json" });
 * console.log(`Total delta: ${result.totals.delta_code} lines`);
 * ```
 */
export function diff(options: DiffOptions): Promise<DiffReceipt>;
