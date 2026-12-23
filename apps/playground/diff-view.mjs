/**
 * Renders a syntax-highlighted unified hunk diff using `diff` (`structuredPatch`)
 * and `@pierre/highlights` (`pierre-dark`), tailored for live `kento fix` inspection.
 */

import { structuredPatch } from "./node_modules/diff/libesm/index.js";

function escapeHtml(str) {
  return str
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
}

function highlightLine(highlights, line) {
  const html = highlights?.highlightToHtml?.(line, "json");
  if (!html) return escapeHtml(line);
  // Extract inner <code>...</code> content from `<pre class="highlights"><code>...</code></pre>`.
  const start = html.indexOf("<code>");
  const end = html.lastIndexOf("</code>");
  if (start === -1 || end === -1) return escapeHtml(line);
  return html.slice(start + 6, end);
}

/**
 * Computes and renders a syntax-highlighted hunk diff between `before` and `after`.
 */
export function renderFixDiffHtml({ before, after, changes, highlights, maxHunks = 32 }) {
  if (!changes || changes.length === 0 || before === after) {
    return `<div class="diff-empty"><strong>0 mechanical fixes needed</strong><p>This document already satisfies all autofixable DTCG 2025.10 rules. Try loading <em>Figma SDS</em>, <em>Microsoft Fluent 2</em>, or <em>IBM Carbon</em> to preview live <code>kento fix</code> diffs.</p></div>`;
  }

  // Group counts by rule
  const ruleCounts = new Map();
  for (const ch of changes) {
    const key = String(ch.rule || ch.kind || "dtcg-fix");
    ruleCounts.set(key, (ruleCounts.get(key) ?? 0) + 1);
  }
  const pills = Array.from(ruleCounts.entries())
    .map(
      ([rule, count]) =>
        `<span class="diff-rule">${escapeHtml(rule)} <strong>×${count}</strong></span>`,
    )
    .join("");

  const patch = structuredPatch(
    "before.tokens.json",
    "after.tokens.json",
    before,
    after,
    "",
    "",
    { context: 2 },
  );

  const visibleHunks = patch.hunks.slice(0, maxHunks);
  const rows = [];

  for (const hunk of visibleHunks) {
    rows.push(
      `<div class="diff-hunk">@@ -${hunk.oldStart},${hunk.oldLines} +${hunk.newStart},${hunk.newLines} @@</div>`,
    );
    let oldLine = hunk.oldStart;
    let newLine = hunk.newStart;
    for (const rawLine of hunk.lines) {
      if (rawLine.startsWith("\\")) continue;
      const prefix = rawLine[0];
      const body = rawLine.slice(1);
      const rendered = highlightLine(highlights, body);
      if (prefix === "-") {
        rows.push(
          `<div class="diff-line del"><span class="ln">${oldLine++}</span><span class="ln"></span><span class="sig">-</span><span class="code">${rendered}</span></div>`,
        );
      } else if (prefix === "+") {
        rows.push(
          `<div class="diff-line add"><span class="ln"></span><span class="ln">${newLine++}</span><span class="sig">+</span><span class="code">${rendered}</span></div>`,
        );
      } else {
        rows.push(
          `<div class="diff-line ctx"><span class="ln">${oldLine++}</span><span class="ln">${newLine++}</span><span class="sig"> </span><span class="code">${rendered}</span></div>`,
        );
      }
    }
  }

  const extra =
    patch.hunks.length > maxHunks
      ? `<div class="diff-more">… showing ${maxHunks} of ${patch.hunks.length} hunks (${changes.length} total fixes)</div>`
      : "";

  return `<div class="diff-summary"><div class="diff-summary-top"><strong>${changes.length} DTCG 2025.10 fix(es) ready</strong><button type="button" class="diff-apply-btn" data-apply-fix>Apply fixes</button></div><div class="diff-rules">${pills}</div></div><div class="diff-body">${rows.join("")}${extra}</div>`;
}
