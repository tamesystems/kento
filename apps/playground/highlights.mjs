/**
 * Thin wrapper around `@pierre/highlights` (https://diffs.com/highlights)
 * using the 6.5KB `emitter.wasm` core + 5 on-demand language lexers
 * (`css`, `typescript`, `swift`, `kotlin`, `json`) with the `pierre-dark` theme.
 */

import {
  codeToHtml,
  init,
  registerLanguages,
  wasmBytes,
} from "./node_modules/@pierre/highlights/dist/highlighter.js";
import emitterWasm from "./node_modules/@pierre/highlights/dist/emitter.wasm.mjs";
import css from "./node_modules/@pierre/highlights/dist/langs/css.js";
import json from "./node_modules/@pierre/highlights/dist/langs/json.js";
import kotlin from "./node_modules/@pierre/highlights/dist/langs/kotlin.js";
import swift from "./node_modules/@pierre/highlights/dist/langs/swift.js";
import typescript from "./node_modules/@pierre/highlights/dist/langs/typescript.js";
import pierreDark from "./node_modules/@pierre/highlights/dist/themes/pierre-dark.js";

const decoder = new TextDecoder();
let ready = false;
let initPromise = null;

export const TARGET_TO_LANG = {
  css: "css",
  tailwind: "css",
  typescript: "typescript",
  "react-native": "typescript",
  swift: "swift",
  kotlin: "kotlin",
  figma: "json",
};

export async function initHighlights() {
  if (ready) return;
  if (!initPromise) {
    initPromise = (async () => {
      const mod = await WebAssembly.compile(wasmBytes(emitterWasm));
      await init(mod);
      registerLanguages([css, typescript, swift, kotlin, json]);
      ready = true;
    })();
  }
  await initPromise;
}

/**
 * Highlights `code` synchronously once `initHighlights()` has resolved.
 * Returns raw HTML `<pre class="highlights"><code>...</code></pre>` or `null` if unavailable.
 */
export function highlightToHtml(code, lang) {
  if (!ready || !lang) return null;
  try {
    const bytes = codeToHtml(code, { lang, theme: pierreDark });
    return decoder.decode(bytes);
  } catch {
    return null;
  }
}
