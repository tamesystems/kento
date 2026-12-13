import type { AuditManifest } from "./index.d.ts";

export interface KentoLintPluginOptions {
  manifest?: AuditManifest;
  manifestPath?: string;
  kentoConfig?: string;
  contexts?: Record<string, string>;
}

export interface KentoLintRule {
  meta: {
    type: "problem" | "suggestion" | "layout";
    docs: { description: string };
    schema: unknown[];
  };
  create(context: Record<string, unknown>): Record<string, unknown>;
}

export interface KentoLintPlugin {
  meta: {
    name: string;
    version: string;
  };
  rules: {
    "no-raw-color": KentoLintRule;
    "no-raw-font-size": KentoLintRule;
    "no-raw-z-index": KentoLintRule;
    "no-invalid-css-var": KentoLintRule;
  };
  configs: {
    recommended: {
      plugins: { kento: KentoLintPlugin };
      rules: Record<string, "error" | "warn" | "off">;
    };
  };
}

export function createKentoLintPlugin(options?: KentoLintPluginOptions): KentoLintPlugin;
export function clearManifestCache(): void;
export const kentoLintPlugin: KentoLintPlugin;
export const rules: KentoLintPlugin["rules"];
export default kentoLintPlugin;
