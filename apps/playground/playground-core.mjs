/**
 * Shared client-side WASM playground controller used by both the unified marketing
 * homepage (`index.html`) and the fullscreen IDE playground (`playground.html`).
 */

export const STARTER_PRESETS = {
  dtcg: JSON.stringify(
    {
      color: {
        $type: "color",
        vermilion: {
          $root: {
            $value: {
              colorSpace: "oklch",
              components: [0.635, 0.205, 27.5],
              hex: "#e8453c",
            },
          },
        },
        ink: {
          900: {
            $value: {
              colorSpace: "srgb",
              components: [0.043, 0.051, 0.071],
              hex: "#0b0d12",
            },
          },
          50: {
            $value: {
              colorSpace: "srgb",
              components: [0.98, 0.976, 0.965],
              hex: "#faf9f6",
            },
          },
        },
        button: {
          primary: {
            background: {
              $value: "{color.vermilion.$root}",
              $description: "Primary CTA background",
            },
            foreground: {
              $value: "{color.ink.50}",
              $description: "Primary CTA label",
            },
          },
        },
      },
      spacing: {
        $type: "dimension",
        md: { $value: { value: 16, unit: "px" } },
        buttonPaddingX: { $value: "{spacing.md}" },
      },
    },
    null,
    2,
  ),
  figma: JSON.stringify(
    {
      meta: {
        variableCollections: {
          "col:1": {
            id: "col:1",
            name: "Theme",
            defaultModeId: "mode:light",
            modes: [{ modeId: "mode:light", name: "Light" }],
          },
        },
        variables: {
          "var:1": {
            id: "var:1",
            name: "color/brand/primary",
            variableCollectionId: "col:1",
            resolvedType: "COLOR",
            valuesByMode: { "mode:light": { r: 0.91, g: 0.27, b: 0.235, a: 1 } },
          },
          "var:2": {
            id: "var:2",
            name: "color/button/bg",
            variableCollectionId: "col:1",
            resolvedType: "COLOR",
            valuesByMode: {
              "mode:light": { type: "VARIABLE_ALIAS", id: "var:1" },
            },
          },
          "var:3": {
            id: "var:3",
            name: "spacing/md",
            variableCollectionId: "col:1",
            resolvedType: "FLOAT",
            scopes: ["GAP"],
            valuesByMode: { "mode:light": 16 },
          },
        },
      },
    },
    null,
    2,
  ),
  "tokens-studio": JSON.stringify(
    {
      global: {
        color: {
          brand: { value: "#e8453c", type: "color" },
          surface: { value: "#faf9f6", type: "color" },
        },
        spacing: {
          md: { value: "16px", type: "spacing" },
        },
      },
    },
    null,
    2,
  ),
};

export async function mountPlayground({
  kento,
  highlights = null,
  diffView = null,
  presetBaseUrl,
  catalogBaseUrl = "./dist/catalogs/",
  initialPreset = "dtcg",
  elements,
}) {
  const {
    editor,
    editorHighlight = null,
    output,
    diagsEl,
    statusEl,
    countEl,
    presetEl,
    strictToggle,
    inputLabel,
    tabs,
    fixBtn,
    formatBtn,
    copyBtn,
    openDocsBtn = null,
  } = elements;

  const brandCache = new Map();
  let activeTarget = "css";
  let lastOutput = "";
  let flashNote = "";
  let isDirty = false;
  let lastDocsBlobUrl = null;

  function syncEditorHighlight() {
    if (!editorHighlight || !highlights) return;
    // Append a trailing newline when text ends with '\n' so backdrop scroll height matches textarea.
    const raw = editor.value.endsWith("\n") ? `${editor.value} ` : editor.value;
    const html = highlights.highlightToHtml(raw, "json");
    if (html) {
      editorHighlight.innerHTML = html;
      editor.classList.add("has-highlight");
      editorHighlight.scrollTop = editor.scrollTop;
      editorHighlight.scrollLeft = editor.scrollLeft;
    }
  }

  function renderOutputCode(text, target) {
    const lang = highlights?.TARGET_TO_LANG?.[target];
    const html = lang ? highlights.highlightToHtml(text, lang) : null;
    if (html) {
      output.innerHTML = html;
    } else {
      output.textContent = text;
    }
  }

  function isDtcgMode() {
    return presetEl.value === "dtcg" || presetEl.value.startsWith("brand:");
  }

  function toDtcgSource() {
    const mode = presetEl.value;
    const raw = editor.value;
    if (isDtcgMode()) return { ok: true, dtcg: raw };
    const res =
      mode === "figma" ? kento.importFigma(raw) : kento.importTokensStudio(raw);
    if (!res.ok) return { ok: false, error: res.error };
    const firstTokenFile = Object.entries(res.files).find(([k]) =>
      k.endsWith(".tokens.json"),
    );
    if (!firstTokenFile) {
      return {
        ok: false,
        error: "Import succeeded but produced no .tokens.json file.",
      };
    }
    return { ok: true, dtcg: firstTokenFile[1] };
  }

  function compileNow() {
    syncEditorHighlight();
    const t0 = performance.now();
    const converted = toDtcgSource();
    if (!converted.ok) {
      statusEl.textContent = "Import error";
      statusEl.className = "status err";
      diagsEl.textContent = converted.error;
      return;
    }

    const strict = strictToggle.checked;
    const parsed = kento.parseAndResolve(converted.dtcg, { strict });
    const tokenCount = Object.keys(parsed.tokens ?? {}).length;

    let res;
    switch (activeTarget) {
      case "css":
        res = kento.compileCss(converted.dtcg, { preserveReferences: true });
        break;
      case "tailwind":
        res = kento.compileTailwind(converted.dtcg, {
          preserveReferences: true,
        });
        break;
      case "typescript":
        res = kento.compileTypeScript(converted.dtcg);
        break;
      case "react-native":
        res = kento.compileReactNative(converted.dtcg);
        break;
      case "swift":
        res = kento.compileSwift(converted.dtcg);
        break;
      case "kotlin":
        res = kento.compileKotlin(converted.dtcg);
        break;
      case "figma":
        res = kento.exportFigma(converted.dtcg, { preserveReferences: true });
        break;
      case "fix-diff":
        res = { ok: true, output: "" };
        break;
    }

    const elapsedMs = (performance.now() - t0).toFixed(1);
    countEl.textContent = `${tokenCount.toLocaleString()} tokens · ${elapsedMs}ms`;

    const diags = parsed.diagnostics ?? [];
    const errors = diags.filter((d) => d.severity === "error");
    const warnings = diags.filter((d) => d.severity === "warning");

    if (errors.length === 0 && warnings.length === 0) {
      statusEl.textContent = `Valid DTCG 2025.10 · ${elapsedMs}ms`;
      statusEl.className = "status ok";
    } else if (errors.length === 0) {
      statusEl.textContent = `Lenient OK · ${warnings.length} warn · ${elapsedMs}ms`;
      statusEl.className = "status warn";
    } else {
      statusEl.textContent = `${errors.length} strict error(s) · ${elapsedMs}ms`;
      statusEl.className = "status err";
    }

    const prefix = flashNote ? `${flashNote}\n` : "";
    flashNote = "";
    if (diags.length === 0) {
      diagsEl.textContent = `${prefix}0 errors · 0 warnings`;
    } else {
      const preview = diags
        .slice(0, 40)
        .map((d) => `${d.severity}[${d.code}]: ${d.message}`);
      if (diags.length > 40) {
        preview.push(`… and ${diags.length - 40} more diagnostics`);
      }
      diagsEl.textContent = prefix + preview.join("\n");
    }

    if (res && res.ok) {
      if (activeTarget === "fix-diff") {
        const fixed = kento.fixDocument(converted.dtcg);
        const beforeFormatted = kento.formatDocument(converted.dtcg);
        const beforeText = beforeFormatted.ok && beforeFormatted.formatted
          ? beforeFormatted.formatted
          : converted.dtcg;
        const afterText = fixed.ok && fixed.changed && fixed.formatted
          ? fixed.formatted
          : beforeText;
        lastOutput = afterText;
        if (diffView) {
          output.innerHTML = diffView.renderFixDiffHtml({
            before: beforeText,
            after: afterText,
            changes: fixed.ok ? fixed.changes : [],
            highlights,
          });
          const applyBtn = output.querySelector("[data-apply-fix]");
          if (applyBtn) {
            applyBtn.addEventListener("click", () => fixBtn.click());
          }
        } else {
          output.textContent = afterText;
        }
        return;
      }

      lastOutput = res.output ?? "";
      renderOutputCode(lastOutput, activeTarget);
    }
  }

  function syncDocsButtonTitle() {
    if (!openDocsBtn) return;
    if (!isDirty && presetEl.value.startsWith("brand:")) {
      openDocsBtn.title = "Open full multi-context generated docs site in a new tab";
    } else {
      openDocsBtn.title = "Compile current tokens into a standalone docs site in a new tab";
    }
  }

  function openStandaloneDocs() {
    if (!isDirty && presetEl.value.startsWith("brand:")) {
      const brand = presetEl.value.slice("brand:".length);
      window.open(`${catalogBaseUrl}${brand}/index.html`, "_blank", "noopener");
      return;
    }
    const converted = toDtcgSource();
    if (!converted.ok) {
      statusEl.textContent = "Import error";
      statusEl.className = "status err";
      diagsEl.textContent = converted.error;
      return;
    }
    const selectedLabel = presetEl.options?.[presetEl.selectedIndex]?.textContent?.trim();
    const docTitle =
      selectedLabel && presetEl.value.startsWith("brand:")
        ? selectedLabel.replace(/\s*\(.*\)\s*$/, "")
        : "Design Tokens";
    const res = kento.compileDocs(converted.dtcg, { title: docTitle });
    if (!res?.ok || !res.output) {
      diagsEl.textContent = res?.error || "Failed to generate standalone docs site.";
      return;
    }
    if (lastDocsBlobUrl) {
      URL.revokeObjectURL(lastDocsBlobUrl);
    }
    const blob = new Blob([res.output], { type: "text/html;charset=utf-8" });
    lastDocsBlobUrl = URL.createObjectURL(blob);
    window.open(lastDocsBlobUrl, "_blank");
  }

  async function loadPreset(value) {
    presetEl.value = value;
    if (value.startsWith("brand:")) {
      const brand = value.slice("brand:".length);
      inputLabel.textContent = `${brand} (loading…)`;
      if (!brandCache.has(brand)) {
        const resp = await fetch(`${presetBaseUrl}${brand}.json`);
        if (!resp.ok) {
          throw new Error(
            `Preset ${brand} not found. Run \`node apps/playground/scripts/build.mjs\`.`,
          );
        }
        brandCache.set(brand, await resp.text());
      }
      editor.value = brandCache.get(brand);
      inputLabel.textContent = `${brand} · real-world corpus (try "Fix DTCG" or uncheck Strict)`;
    } else {
      editor.value = STARTER_PRESETS[value] ?? STARTER_PRESETS.dtcg;
      inputLabel.textContent =
        value === "dtcg"
          ? "tokens.json (DTCG 2025.10)"
          : value === "figma"
            ? "figma-variables.json (auto-converted to DTCG 2025.10)"
            : "tokens-studio.json (auto-upgraded to DTCG 2025.10)";
    }
    isDirty = false;
    syncDocsButtonTitle();
    compileNow();
  }

  for (const btn of tabs) {
    btn.addEventListener("click", () => {
      activeTarget = btn.dataset.target;
      for (const t of tabs) t.classList.toggle("active", t === btn);
      compileNow();
    });
  }

  presetEl.addEventListener("change", async () => {
    try {
      await loadPreset(presetEl.value);
    } catch (err) {
      statusEl.textContent = "Preset load failed";
      statusEl.className = "status err";
      diagsEl.textContent = String(err);
    }
  });

  strictToggle.addEventListener("change", compileNow);

  fixBtn.addEventListener("click", () => {
    if (!isDtcgMode()) return;
    const fixed = kento.fixDocument(editor.value);
    if (fixed.ok && fixed.changed && fixed.formatted) {
      editor.value = fixed.formatted;
      isDirty = true;
      syncDocsButtonTitle();
      flashNote = `✓ kento fix applied ${fixed.changes.length} DTCG 2025.10 upgrade(s)`;
      compileNow();
    } else if (fixed.ok) {
      flashNote = "✓ No mechanical fixes needed";
      compileNow();
    }
  });

  formatBtn.addEventListener("click", () => {
    if (!isDtcgMode()) return;
    const fmt = kento.formatDocument(editor.value);
    if (fmt.ok && fmt.formatted) {
      editor.value = fmt.formatted;
      isDirty = true;
      syncDocsButtonTitle();
      compileNow();
    }
  });

  if (openDocsBtn) {
    openDocsBtn.addEventListener("click", openStandaloneDocs);
  }

  copyBtn.addEventListener("click", () => {
    if (navigator.clipboard) {
      navigator.clipboard.writeText(lastOutput);
      const prev = copyBtn.textContent;
      copyBtn.textContent = "Copied";
      setTimeout(() => {
        copyBtn.textContent = prev;
      }, 1200);
    }
  });

  editor.addEventListener("input", () => {
    isDirty = true;
    syncDocsButtonTitle();
    compileNow();
  });
  if (editorHighlight) {
    editor.addEventListener("scroll", () => {
      editorHighlight.scrollTop = editor.scrollTop;
      editorHighlight.scrollLeft = editor.scrollLeft;
    });
  }

  try {
    await Promise.all([
      kento.init(),
      highlights ? highlights.initHighlights().catch(() => {}) : Promise.resolve(),
    ]);
    await loadPreset(initialPreset);
  } catch (err) {
    statusEl.textContent = "WASM load failed";
    statusEl.className = "status err";
    diagsEl.textContent = `Build the WASM bundle first: npm --prefix packages/kento run build:wasm\n${err}`;
  }

  return { loadPreset, compileNow };
}
