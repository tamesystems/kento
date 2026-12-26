export type Severity = "error" | "warning" | "info";

export interface Diagnostic {
  severity: Severity;
  code: string;
  message: string;
  token_path?: string | null;
  source?: string | null;
}

export interface DtcgColor {
  colorSpace: string;
  components: [number | "none", number | "none", number | "none"];
  alpha?: number;
  hex?: string;
}

export interface ResolvedToken {
  path: string;
  token_type?: string | null;
  value: unknown;
  typed?: { kind: string; value: unknown } | null;
  alias_chain?: string[];
  description?: string | null;
  deprecated?: boolean | string | null;
  source?: string | null;
}

export interface ResolveResponse {
  ok: boolean;
  tokens: Record<string, ResolvedToken>;
  diagnostics: Diagnostic[];
}

export interface CompileTextResponse {
  ok: boolean;
  output?: string;
  diagnostics: Diagnostic[];
}

export interface FormatResponse {
  ok: boolean;
  formatted?: string;
  error?: string;
}

export interface ContrastResponse {
  ok: boolean;
  ratio?: number;
  aa_normal?: boolean;
  aa_large?: boolean;
  aaa_normal?: boolean;
  aaa_large?: boolean;
  error?: string;
}

export type SemVerBump = "none" | "patch" | "minor" | "major";

export interface SemanticDiff {
  suggested_bump: SemVerBump;
  summary: {
    breaking: number;
    added: number;
    modified: number;
    removed: number;
    deprecated: number;
  };
  changes: Array<{
    path: string;
    severity: "breaking" | "additive" | "patch";
    kind: Record<string, unknown>;
  }>;
}

export interface ProjectCheckResponse {
  ok: boolean;
  loaded_files: number;
  token_count: number;
  resolved_count: number;
  active_contexts: Record<string, string>;
  errors: number;
  warnings: number;
  diagnostics: Diagnostic[];
}

export interface ProjectResolveResponse {
  ok: boolean;
  spec: string;
  active_contexts: Record<string, string>;
  tokens: Record<string, ResolvedToken>;
  diagnostics: Diagnostic[];
}

export interface ProjectBuildResponse {
  ok: boolean;
  loaded_files: number;
  token_count: number;
  active_contexts: Record<string, string>;
  files: Array<{ path: string; contents: string }>;
  diagnostics: Diagnostic[];
}

export interface ProjectInspectResponse {
  ok: boolean;
  path?: string;
  active_contexts: Record<string, string>;
  resolved?: ResolvedToken;
  direct_dependencies: string[];
  transitive_dependents: string[];
  error?: string;
}

export interface ProjectLintResponse {
  ok: boolean;
  errors: number;
  warnings: number;
  infos: number;
  diagnostics: Diagnostic[];
}

export interface ProjectDiffResponse {
  ok: boolean;
  diff?: SemanticDiff;
  diagnostics: Diagnostic[];
}

export interface ImportResponse {
  ok: boolean;
  token_count: number;
  sets_imported: number;
  modes_imported: number;
  files: Record<string, string>;
  /** What the import left for `kento check` to report, one message each. */
  warnings: string[];
  error?: string;
}

export interface TestCaseResult {
  name: string;
  kind: string;
  context: string;
  passed: boolean;
  message: string;
}

export interface TestReport {
  passed: number;
  failed: number;
  cases: TestCaseResult[];
}

export interface ProjectTestResponse {
  ok: boolean;
  report?: TestReport;
  error?: string;
}

export function init(
  moduleOrPath?: RequestInfo | URL | Response | BufferSource | WebAssembly.Module,
): Promise<void>;

export function initFromBytes(bytesOrModule: BufferSource | WebAssembly.Module): void;

export function parseAndResolve(
  tokens: string | Record<string, unknown>,
  options?: { strict?: boolean },
): ResolveResponse;

export function compileCss(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileTypeScript(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileReactNative(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileTailwind(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileSwift(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileKotlin(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileDocs(
  tokens: string | Record<string, unknown>,
  options?: { title?: string },
): CompileTextResponse;

export function exportFigma(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileFlutter(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileScss(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileAndroidXml(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileTailwindV3(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileStylex(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileVanillaExtract(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function exportTokensStudio(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean } & TokensStudioRootOptions,
): CompileTextResponse;

export function compileLit(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compileDtcgBundle(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

export function compilePanda(
  tokens: string | Record<string, unknown>,
): CompileTextResponse;

export function compileUnoCss(
  tokens: string | Record<string, unknown>,
  options?: { preserveReferences?: boolean },
): CompileTextResponse;

/**
 * How an import classifies. `roles` reads names as whole words when they decide a type
 * (`lightweight` is not a font weight, `zIndex` is a z-index). For Figma it also lets a
 * variable's scopes decide before its name (effect and paragraph-indent scopes are lengths)
 * and gives variables linked by aliases one type; scopes that cannot be reconciled make the
 * import fail (`ok: false`). Off by default.
 */
export interface ImportOptions {
  roles?: boolean;
}

export function importFigma(
  figmaPayload: string | Record<string, unknown>,
  options?: ImportOptions,
): ImportResponse;

/**
 * `rootKey` is the child key a Tokens Studio document uses for a group's `$root` token
 * (`color.blue.$root` as `color.blue.DEFAULT`). An export writes every `$root` token there
 * and references to match; an import with the same key turns them back.
 */
export interface TokensStudioRootOptions {
  rootKey?: string;
}

export function importTokensStudio(
  tokensStudioPayload: string | Record<string, unknown>,
  options?: TokensStudioRootOptions,
): ImportResponse;

export function importCss(rawCss: string, options?: ImportOptions): ImportResponse;

export function importStyleDictionary(
  sdPayload: string | Record<string, unknown>,
): ImportResponse;

export function diffDocuments(
  base: string | Record<string, unknown>,
  head: string | Record<string, unknown>,
): SemanticDiff;

export interface FixChange {
  token_path: string;
  rule: string;
  description: string;
}

export interface FixResponse {
  ok: boolean;
  changed: boolean;
  formatted?: string;
  changes: FixChange[];
  error?: string;
}

export function formatDocument(
  tokens: string | Record<string, unknown>,
): FormatResponse;

export function fixDocument(
  tokens: string | Record<string, unknown>,
): FixResponse;

export interface CompositeColorResponse {
  ok: boolean;
  color?: DtcgColor;
  css?: string;
  error?: string;
}

export function checkColorContrast(
  foreground: string | DtcgColor,
  background: string | DtcgColor,
  over?: string | DtcgColor,
): ContrastResponse;

export function compositeColor(
  foreground: string | DtcgColor,
  background: string | DtcgColor,
): CompositeColorResponse;

export function checkProject(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectCheckResponse;

export function resolveProject(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectResolveResponse;

export function buildProject(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectBuildResponse;

/**
 * Builds one checked interop document. The project's configured targets do not run; the
 * response's only file is the document.
 */
export function exportProject(
  manifestToml: string,
  files: Record<string, string>,
  format: "figma" | "tokens-studio",
  contexts?: Record<string, string>,
  options?: TokensStudioRootOptions,
): ProjectBuildResponse;

export function inspectProjectToken(
  manifestToml: string,
  files: Record<string, string>,
  tokenPath: string,
  contexts?: Record<string, string>,
): ProjectInspectResponse;

export function lintProject(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectLintResponse;

export function diffProjects(
  base: {
    manifestToml: string;
    files: Record<string, string>;
    contexts?: Record<string, string>;
  },
  head: {
    manifestToml: string;
    files: Record<string, string>;
    contexts?: Record<string, string>;
  },
): ProjectDiffResponse;

export function testProject(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectTestResponse;

export function renderDiffMarkdown(
  baseLabel: string,
  headLabel: string,
  diff: SemanticDiff,
): string;

export function renderTestMarkdown(report: TestReport): string;

export function renderLintMarkdown(diagnostics: Diagnostic[]): string;

export type DriftStatus = "up_to_date" | "stale" | "missing";

export interface FileDrift {
  path: string;
  status: DriftStatus;
  expected_bytes: number;
  actual_bytes?: number;
}

export interface BuildCheckReport {
  ok: boolean;
  checked: number;
  up_to_date: number;
  stale: number;
  missing: number;
  files: FileDrift[];
}

export interface ProjectCheckBuildResponse {
  ok: boolean;
  report?: BuildCheckReport;
  diagnostics: Diagnostic[];
}

export interface CheckBuildResult extends BuildCheckReport {
  diagnostics: Diagnostic[];
}

export type AuditRule =
  | "raw-color"
  | "raw-font-size"
  | "raw-z-index"
  | "broken-css-var"
  | "deprecated-css-var";

export interface TokenSuggestion {
  token_path: string;
  css_var: string;
  token_value: string;
  distance: number;
  exact: boolean;
}

export interface AuditFinding {
  rule: AuditRule;
  severity: "error" | "warning";
  file: string;
  line: number;
  column: number;
  raw_value: string;
  property?: string;
  message: string;
  suggestion?: TokenSuggestion;
  fingerprint: string;
}

export interface UnusedToken {
  path: string;
  css_var: string;
  token_type?: string;
  deprecated: boolean;
}

export interface AuditBaseline {
  version: number;
  entries: string[];
}

export interface AuditReport {
  ok: boolean;
  scanned_files: number;
  findings_count: number;
  suppressed_by_baseline: number;
  stale_baseline_entries: number;
  findings: AuditFinding[];
  unused_tokens?: UnusedToken[];
}

export interface AuditManifest {
  version: number;
  css_var_prefix?: string;
  css_var_namespaces: string[];
  rem_base: number;
  colors: Array<{
    path: string;
    css_var: string;
    hex: string;
    css_value: string;
    oklab: [number, number, number];
    alpha: number;
    deprecated: boolean;
    is_semantic: boolean;
    context?: string;
  }>;
  font_sizes: Array<{
    path: string;
    css_var: string;
    px: number;
    css_value: string;
    deprecated: boolean;
  }>;
  z_indices: Array<{
    path: string;
    css_var: string;
    value: number;
    deprecated: boolean;
  }>;
  css_vars: Record<
    string,
    { path: string; css_value: string; deprecated?: string | null }
  >;
  all_tokens: string[];
  alias_edges: Record<string, string[]>;
  generated_outputs: string[];
  config: {
    include: string[];
    exclude: string[];
    css_var_prefix?: string;
    allow_colors: string[];
    allow_font_sizes: string[];
    allow_z_index: number[];
    rem_base: number;
    max_color_distance: number;
    baseline?: string;
    check_colors: boolean;
    check_font_sizes: boolean;
    check_z_index: boolean;
    check_css_vars: boolean;
  };
}

export interface ProjectAuditManifestResponse {
  ok: boolean;
  manifest?: AuditManifest;
  diagnostics: Diagnostic[];
  error?: string;
}

export interface ProjectAuditResponse {
  ok: boolean;
  report?: AuditReport;
  manifest?: AuditManifest;
  diagnostics: Diagnostic[];
  error?: string;
}

export function checkBuildProject(
  manifestToml: string,
  files: Record<string, string>,
  existingOutputs: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectCheckBuildResponse;

export function exportAuditManifest(
  manifestToml: string,
  files: Record<string, string>,
  contexts?: Record<string, string>,
): ProjectAuditManifestResponse;

export function auditProject(
  manifestToml: string,
  tokenFiles: Record<string, string>,
  sourceFiles: Record<string, string>,
  options?: {
    contexts?: Record<string, string>;
    reportUnused?: boolean;
    report_unused?: boolean;
    baseline?: AuditBaseline | null;
  },
): ProjectAuditResponse;

export function renderAuditText(report: AuditReport): string;
export function renderAuditMarkdown(report: AuditReport): string;
export function renderAuditSarif(report: AuditReport): string;

// Node.js filesystem helpers (exported by `@tamesystems/kento/node`)
export function loadProjectFromDisk(manifestPath?: string | null): {
  manifestToml: string;
  files: Record<string, string>;
  baseDir: string;
};

/**
 * Writes build outputs to disk. Throws, before writing any contents, when two outputs are one
 * file on disk or an output path is not a regular file.
 */
export function writeOutputs(
  baseDir: string,
  files: { path: string; contents: string }[],
): string[];

export function checkBuild(
  manifestOrOptions?:
    | string
    | { manifest?: string; cwd?: string; contexts?: Record<string, string> },
  options?: { contexts?: Record<string, string> },
): CheckBuildResult;

export function loadAuditManifest(
  manifestPath?: string | null,
  contexts?: Record<string, string>,
): {
  manifest: AuditManifest;
  baseDir: string;
  manifestToml: string;
  files: Record<string, string>;
};

export function auditDirectory(options?: {
  manifest?: string;
  cwd?: string;
  contexts?: Record<string, string>;
  include?: string[];
  exclude?: string[];
  reportUnused?: boolean;
  baseline?: string | AuditBaseline;
  writeBaseline?: string;
}): ProjectAuditResponse & {
  baselineWritten?: string;
  baselineCount?: number;
};
