//! Embedded zero-dependency interactive script for Kento's generated HTML token catalog.

pub(crate) const CATALOG_JS: &str = r#"
(() => {
  const DATA = JSON.parse(document.getElementById("kento-catalog-data").textContent || "{}");
  const qInput = document.getElementById("q");
  const ctxSelect = document.getElementById("ctx");
  const ctxLabel = document.getElementById("ctx-label");
  const resultMeta = document.getElementById("result-meta");
  const emptyState = document.getElementById("empty-state");
  const inspector = document.getElementById("inspector");
  const inspectorInner = document.getElementById("inspector-inner");
  const sidebar = document.getElementById("sidebar");
  const toastEl = document.getElementById("toast");

  const items = Array.from(document.querySelectorAll("[data-token-item]"));
  const sections = Array.from(document.querySelectorAll(".group-section"));
  const typeButtons = Array.from(document.querySelectorAll("[data-filter-type]"));
  const groupLinks = Array.from(document.querySelectorAll("[data-nav-group]"));
  const viewButtons = Array.from(document.querySelectorAll("[data-set-view]"));

  let activeType = "all";
  let activeGroup = "all";
  let activeCtx = ctxSelect ? ctxSelect.value : (DATA.defaultContext || "default");
  let activeSnippetTab = "css";
  let selectedPath = null;
  let toastTimer = null;

  function showToast(msg) {
    toastEl.textContent = msg;
    toastEl.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toastEl.classList.remove("show"), 1600);
  }

  function copyText(text, label) {
    if (navigator.clipboard && text) {
      navigator.clipboard.writeText(text).then(
        () => showToast(label ? `Copied ${label}` : "Copied"),
        () => showToast("Copy failed"),
      );
    }
  }

  function currentTokensMap() {
    return (DATA.contexts && DATA.contexts[activeCtx]) || {};
  }

  function applyFilters() {
    const term = (qInput.value || "").trim().toLowerCase();
    if (ctxSelect) activeCtx = ctxSelect.value;
    if (ctxLabel) ctxLabel.textContent = activeCtx;

    let visibleCount = 0;
    const seenVisible = new Set();

    for (const el of items) {
      const ctxOk = !el.dataset.ctx || el.dataset.ctx === activeCtx;
      const typeOk = activeType === "all" || el.dataset.type === activeType;
      const groupOk = activeGroup === "all" || el.dataset.group === activeGroup;
      const termOk = !term || (el.dataset.search || "").includes(term);
      const show = ctxOk && typeOk && groupOk && termOk;
      el.style.display = show ? "" : "none";
      if (show && el.dataset.path) {
        seenVisible.add(el.dataset.path);
      }
    }

    visibleCount = seenVisible.size;

    for (const sec of sections) {
      const secItems = Array.from(sec.querySelectorAll("[data-token-item]"));
      const uniqueInSec = new Set(
        secItems
          .filter((el) => el.style.display !== "none")
          .map((el) => el.dataset.path),
      );
      const hasAny = uniqueInSec.size > 0;
      sec.style.display = hasAny ? "" : "none";
      const cnt = sec.querySelector(".group-count");
      if (cnt) cnt.textContent = `${uniqueInSec.size} token${uniqueInSec.size === 1 ? "" : "s"}`;
    }

    const totalInCtx = Object.keys(currentTokensMap()).length;
    if (resultMeta) {
      resultMeta.textContent =
        visibleCount === totalInCtx
          ? `${totalInCtx} tokens`
          : `${visibleCount} of ${totalInCtx} tokens`;
    }
    if (emptyState) {
      emptyState.style.display = visibleCount === 0 ? "block" : "none";
    }

    if (selectedPath && currentTokensMap()[selectedPath]) {
      renderInspector(selectedPath, false);
    } else {
      const firstPath = Array.from(seenVisible)[0] || Object.keys(currentTokensMap())[0];
      if (firstPath) renderInspector(firstPath, false);
    }
  }

  function escHtml(s) {
    return String(s ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  }

  // Previews are drawn by the generator, never here. The inspector's preview is an inert
  // <template>; the small color swatches are copies of the one in the token's table row.
  function previewNode(tok) {
    const tpl = document.getElementById(`pv-${tok.preview}`);
    return tpl ? tpl.content.cloneNode(true) : "";
  }

  const rowSwatches = new Map();
  for (const row of document.querySelectorAll('tr[data-token-item][data-type="color"]')) {
    const fill = row.querySelector(".preview-cell .mini-swatch > span");
    if (fill) rowSwatches.set(`${row.dataset.ctx || ""}\n${row.dataset.path}`, fill);
  }
  function rowSwatch(ctx, path) {
    return rowSwatches.get(`${ctx}\n${path}`) || rowSwatches.get(`\n${path}`);
  }
  function swatchSlot(ctx, path, size) {
    return `<span class="mini-swatch" style="width:${size}px;height:${size}px;border-radius:4px" data-swatch-ctx="${escHtml(ctx)}" data-swatch-path="${escHtml(path)}"></span>`;
  }
  function fillSwatches(root) {
    for (const slot of root.querySelectorAll("[data-swatch-path]")) {
      const fill = rowSwatch(slot.dataset.swatchCtx, slot.dataset.swatchPath);
      if (fill) slot.appendChild(fill.cloneNode(true));
    }
  }

  function wireMotionStage() {
    const stage = document.getElementById("insp-motion-stage");
    const track = document.getElementById("insp-motion-track");
    const dot = document.getElementById("insp-motion-dot");
    if (!stage || !track || !dot) return;
    const fill = document.getElementById("insp-motion-fill");
    const ghost = document.getElementById("insp-motion-ghost");
    const replayBtn = document.getElementById("insp-motion-replay");
    const lanes = document.getElementById("insp-motion-lanes");

    // Duration, delay and easing are the stage's own --motion-* properties.
    const timing = "var(--motion-dur) var(--motion-ease) var(--motion-delay)";

    let toEnd = true;
    function play(resetFirst) {
      const travel = Math.max(24, track.clientWidth - dot.offsetWidth - 10);
      const ghostTravel = ghost ? Math.max(24, track.clientWidth - ghost.offsetWidth - 10) : travel;
      if (resetFirst) {
        dot.style.transition = "none";
        dot.style.transform = "translateX(0px)";
        if (fill) {
          fill.style.transition = "none";
          fill.style.width = "0px";
        }
        if (ghost) {
          ghost.style.transition = "none";
          ghost.style.transform = "translateX(0px)";
        }
        // Force layout reflow so the browser restarts the transition cleanly
        void dot.offsetWidth;
        toEnd = true;
      }
      const targetX = toEnd ? travel : 0;
      const ghostX = toEnd ? ghostTravel : 0;
      const fillW = toEnd ? track.clientWidth : 0;
      requestAnimationFrame(() => {
        dot.style.transition = `transform ${timing}`;
        dot.style.transform = `translateX(${targetX}px)`;
        if (fill) {
          fill.style.transition = `width ${timing}`;
          fill.style.width = `${fillW}px`;
        }
        if (ghost) {
          ghost.style.transition = "transform var(--motion-dur) linear var(--motion-delay)";
          ghost.style.transform = `translateX(${ghostX}px)`;
        }
      });
      toEnd = !toEnd;
    }

    if (replayBtn) {
      replayBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        play(true);
      });
    }
    if (lanes) {
      lanes.addEventListener("click", () => play(true));
    }
    requestAnimationFrame(() => play(true));
  }

  function renderInspector(path, openDrawer) {
    const map = currentTokensMap();
    const tok = map[path];
    if (!tok) return;
    selectedPath = path;

    for (const el of items) {
      el.classList.toggle("selected", el.dataset.path === path && (!el.dataset.ctx || el.dataset.ctx === activeCtx));
    }

    const snippets = tok.snippets || {};
    const snippetNotes = tok.snippetNotes || {};
    const tabs = (DATA.snippetTabs || []).filter(([id]) => snippets[id]);
    if (!snippets[activeSnippetTab]) activeSnippetTab = tabs.length ? tabs[0][0] : "";
    const activeTabLabel = (tabs.find(([id]) => id === activeSnippetTab) || ["", "Snippet"])[1];

    const depHtml = tok.deprecated
      ? `<div class="badge badge-dep badge-wrap" style="align-self:flex-start">Deprecated${typeof tok.deprecated === "string" ? `: ${escHtml(tok.deprecated)}` : ""}</div>`
      : "";

    const aliasHtml =
      tok.aliasChain && tok.aliasChain.length
        ? `<div class="insp-section">
             <div class="insp-label">Alias Lineage</div>
             <div class="lineage-list">
               ${tok.aliasChain
                 .map((p) => `<button type="button" class="lineage-chip" data-jump-token="${escHtml(p)}">→ ${escHtml(p)}</button>`)
                 .join("")}
             </div>
           </div>`
        : "";

    const depsHtml =
      tok.dependents && tok.dependents.length
        ? `<div class="insp-section">
             <div class="insp-label">Dependents (${tok.dependents.length})</div>
             <div class="lineage-list">
               ${tok.dependents
                 .slice(0, 12)
                 .map((p) => `<button type="button" class="lineage-chip" data-jump-token="${escHtml(p)}">${escHtml(p)}</button>`)
                 .join("")}
               ${tok.dependents.length > 12 ? `<span class="badge">+${tok.dependents.length - 12} more</span>` : ""}
             </div>
           </div>`
        : "";

    const ctxKeys = Object.keys(DATA.contexts || {});
    const ctxCompareHtml =
      ctxKeys.length > 1
        ? `<div class="insp-section">
             <div class="insp-label">Across Contexts</div>
             <div class="ctx-compare-list">
               ${ctxKeys
                 .map((cn) => {
                   const ct = DATA.contexts[cn] && DATA.contexts[cn][path];
                   if (!ct) return "";
                   const sw = ct.type === "color" && rowSwatch(cn, path) ? swatchSlot(cn, path, 16) : "";
                   return `<button type="button" class="ctx-compare-btn${cn === activeCtx ? " active" : ""}" data-switch-ctx="${escHtml(cn)}">
                     <span class="ctx-compare-left">${sw}${escHtml(cn)}</span>
                     <span class="ctx-compare-val" title="${escHtml(ct.cssValue)}">${escHtml(ct.hex || ct.cssValue)}</span>
                   </button>`;
                 })
                 .join("")}
             </div>
           </div>`
        : "";

    inspectorInner.innerHTML = `
      <div class="inspector-head">
        <div>
          <div class="inspector-kicker">${escHtml(tok.type)} · ${escHtml(activeCtx)}</div>
          <h3 class="inspector-title">${escHtml(tok.path)}</h3>
        </div>
        <button type="button" class="inspector-close" id="insp-close" aria-label="Close inspector">✕</button>
      </div>
      ${depHtml}
      <div id="insp-preview"></div>
      ${tok.description ? `<div class="insp-section"><div class="insp-label">Description</div><p class="insp-desc">${escHtml(tok.description)}</p></div>` : ""}
      ${tabs.length ? `<div class="insp-section">
        <div class="insp-label">Platform Usage${DATA.snippetDefaults ? " · default examples (no targets configured)" : ""}</div>
        <div class="code-panel">
          <div class="code-tabs">
            ${tabs
              .map(
                ([id, lbl]) =>
                  `<button type="button" class="code-tab${id === activeSnippetTab ? " active" : ""}" data-snippet-tab="${escHtml(id)}">${escHtml(lbl)}</button>`,
              )
              .join("")}
          </div>
          <div class="code-body">
            <code id="insp-code">${escHtml(snippets[activeSnippetTab])}</code>
            <button type="button" class="copy-btn" id="insp-copy">Copy</button>
          </div>
        </div>
        ${snippetNotes[activeSnippetTab] ? `<p class="insp-desc">${escHtml(snippetNotes[activeSnippetTab])}</p>` : ""}
      </div>` : ""}
      ${ctxCompareHtml}
      <div class="insp-section">
        <div class="insp-label">Resolved Spec Properties</div>
        <div class="kv-list">
          ${tok.cssVar ? `<div class="kv-row"><span class="kv-k">CSS Variable</span><span class="kv-v">${escHtml(tok.cssVar)}</span></div>` : ""}
          <div class="kv-row"><span class="kv-k">Value</span><span class="kv-v">${escHtml(tok.cssValue)}</span></div>
          ${tok.hex ? `<div class="kv-row"><span class="kv-k">sRGB Hex</span><span class="kv-v">${escHtml(tok.hex)}</span></div>` : ""}
          ${tok.colorSpace ? `<div class="kv-row"><span class="kv-k">Color Space</span><span class="kv-v">${escHtml(tok.colorSpace)}</span></div>` : ""}
          <div class="kv-row"><span class="kv-k">Blast Radius</span><span class="kv-v">${(tok.dependents || []).length} dependent${(tok.dependents || []).length === 1 ? "" : "s"}</span></div>
        </div>
      </div>
      ${aliasHtml}
      ${depsHtml}
    `;

    document.getElementById("insp-preview").replaceWith(previewNode(tok));
    fillSwatches(inspectorInner);

    const closeBtn = document.getElementById("insp-close");
    if (closeBtn) closeBtn.addEventListener("click", () => inspector.classList.remove("open"));
    const copyBtn = document.getElementById("insp-copy");
    if (copyBtn) {
      copyBtn.addEventListener("click", () => {
        copyText(snippets[activeSnippetTab], activeTabLabel);
      });
    }
    for (const tabBtn of inspectorInner.querySelectorAll("[data-snippet-tab]")) {
      tabBtn.addEventListener("click", () => {
        activeSnippetTab = tabBtn.dataset.snippetTab;
        renderInspector(path, false);
      });
    }
    for (const ctxBtn of inspectorInner.querySelectorAll("[data-switch-ctx]")) {
      ctxBtn.addEventListener("click", () => {
        const nextCtx = ctxBtn.dataset.switchCtx;
        if (ctxSelect) ctxSelect.value = nextCtx;
        activeCtx = nextCtx;
        applyFilters();
      });
    }
    for (const jumpBtn of inspectorInner.querySelectorAll("[data-jump-token]")) {
      jumpBtn.addEventListener("click", () => {
        const target = jumpBtn.dataset.jumpToken;
        selectAndScrollToToken(target);
      });
    }

    if (openDrawer) inspector.classList.add("open");
    wireMotionStage();
  }

  function selectAndScrollToToken(path) {
    activeType = "all";
    activeGroup = "all";
    qInput.value = "";
    for (const b of typeButtons) b.classList.toggle("active", b.dataset.filterType === "all");
    for (const g of groupLinks) g.classList.toggle("active", g.dataset.navGroup === "all");
    applyFilters();
    renderInspector(path, true);
    const match = items.find(
      (el) => el.dataset.path === path && el.style.display !== "none",
    );
    if (match) match.scrollIntoView({ behavior: "smooth", block: "center" });
  }

  // Click any token card or table row to inspect
  for (const el of items) {
    el.addEventListener("click", () => {
      if (el.dataset.path) renderInspector(el.dataset.path, true);
    });
  }

  // Click-to-copy code elements inside rows (without breaking row selection)
  for (const el of document.querySelectorAll("code.copyable")) {
    el.addEventListener("click", (e) => {
      e.stopPropagation();
      copyText(el.textContent || "", el.textContent || "");
    });
  }

  // Sidebar type filters
  for (const btn of typeButtons) {
    btn.addEventListener("click", () => {
      activeType = btn.dataset.filterType;
      for (const b of typeButtons) b.classList.toggle("active", b === btn);
      applyFilters();
      sidebar.classList.remove("open");
    });
  }

  // Sidebar group nav
  for (const link of groupLinks) {
    link.addEventListener("click", () => {
      activeGroup = link.dataset.navGroup;
      for (const g of groupLinks) g.classList.toggle("active", g === link);
      applyFilters();
      sidebar.classList.remove("open");
    });
  }

  // View toggle (Visual / Table)
  for (const btn of viewButtons) {
    btn.addEventListener("click", () => {
      document.body.dataset.view = btn.dataset.setView;
      for (const b of viewButtons) b.classList.toggle("active", b === btn);
    });
  }

  // Context selector & synced context pills
  if (ctxSelect) {
    ctxSelect.addEventListener("change", () => {
      activeCtx = ctxSelect.value;
      applyFilters();
    });
  }

  // Search input
  qInput.addEventListener("input", applyFilters);

  // Dark UI toggle
  const toggleBtn = document.getElementById("toggle");
  const toggleLabel = document.getElementById("toggle-label");
  function syncThemeButton() {
    const isDark = document.documentElement.dataset.ui === "dark";
    if (toggleLabel) toggleLabel.textContent = isDark ? "Light" : "Dark";
  }
  toggleBtn.addEventListener("click", () => {
    const root = document.documentElement;
    root.dataset.ui = root.dataset.ui === "dark" ? "" : "dark";
    syncThemeButton();
  });

  // Mobile sidebar drawer
  const menuBtn = document.getElementById("mobile-menu");
  if (menuBtn) {
    menuBtn.addEventListener("click", () => sidebar.classList.toggle("open"));
  }

  // ── ⌘K Command Palette ──
  const cmdBackdrop = document.getElementById("cmd-backdrop");
  const cmdInput = document.getElementById("cmd-input");
  const cmdResults = document.getElementById("cmd-results");
  let cmdIndex = 0;
  let cmdMatches = [];

  function openCmd() {
    cmdBackdrop.classList.add("open");
    cmdInput.value = "";
    renderCmdResults("");
    cmdInput.focus();
  }
  function closeCmd() {
    cmdBackdrop.classList.remove("open");
  }

  function renderCmdResults(query) {
    const term = query.trim().toLowerCase();
    const list = Object.values(currentTokensMap());
    cmdMatches = list
      .filter((t) => {
        if (!term) return true;
        return (
          t.path.toLowerCase().includes(term) ||
          (t.cssVar || "").toLowerCase().includes(term) ||
          t.type.toLowerCase().includes(term) ||
          t.cssValue.toLowerCase().includes(term) ||
          (t.description || "").toLowerCase().includes(term)
        );
      })
      .slice(0, 24);
    cmdIndex = 0;
    paintCmdList();
  }

  function paintCmdList() {
    if (!cmdMatches.length) {
      cmdResults.innerHTML = '<div class="cmd-empty">No matching tokens</div>';
      return;
    }
    cmdResults.innerHTML = cmdMatches
      .map((t, idx) => {
        const swatch =
          t.type === "color" && rowSwatch(activeCtx, t.path)
            ? swatchSlot(activeCtx, t.path, 18)
            : `<span class="type-dot dot-${escHtml(t.type)}"></span>`;
        return `<button type="button" class="cmd-item${idx === cmdIndex ? " active" : ""}" data-cmd-idx="${idx}">
          <span class="cmd-item-left">${swatch}<span class="cmd-item-path">${escHtml(t.path)}</span></span>
          <span class="cmd-item-val">${escHtml(t.cssValue)}</span>
        </button>`;
      })
      .join("");
    fillSwatches(cmdResults);
    for (const btn of cmdResults.querySelectorAll("[data-cmd-idx]")) {
      btn.addEventListener("click", () => {
        const tok = cmdMatches[Number(btn.dataset.cmdIdx)];
        if (tok) {
          closeCmd();
          selectAndScrollToToken(tok.path);
        }
      });
    }
  }

  document.getElementById("cmd-trigger").addEventListener("click", openCmd);
  cmdBackdrop.addEventListener("click", (e) => {
    if (e.target === cmdBackdrop) closeCmd();
  });
  cmdInput.addEventListener("input", () => renderCmdResults(cmdInput.value));
  cmdInput.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (cmdMatches.length) {
        cmdIndex = (cmdIndex + 1) % cmdMatches.length;
        paintCmdList();
      }
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (cmdMatches.length) {
        cmdIndex = (cmdIndex - 1 + cmdMatches.length) % cmdMatches.length;
        paintCmdList();
      }
    } else if (e.key === "Enter") {
      e.preventDefault();
      const tok = cmdMatches[cmdIndex];
      if (tok) {
        closeCmd();
        selectAndScrollToToken(tok.path);
      }
    } else if (e.key === "Escape") {
      closeCmd();
    }
  });

  document.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      if (cmdBackdrop.classList.contains("open")) closeCmd();
      else openCmd();
    } else if (e.key === "/" && document.activeElement !== qInput && !cmdBackdrop.classList.contains("open")) {
      e.preventDefault();
      openCmd();
    } else if (e.key === "Escape") {
      closeCmd();
      inspector.classList.remove("open");
      sidebar.classList.remove("open");
    }
  });

  // Auto-match OS dark preference when standalone
  if (window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches) {
    document.documentElement.dataset.ui = "dark";
  }
  syncThemeButton();
  applyFilters();
})();
"#;
