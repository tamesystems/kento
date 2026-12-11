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

  function contrastBadgeHtml(ratio) {
    if (ratio == null) return "";
    if (ratio >= 7) return '<span class="badge badge-pass">AAA</span>';
    if (ratio >= 4.5) return '<span class="badge badge-pass">AA</span>';
    if (ratio >= 3) return '<span class="badge badge-dep">AA+</span>';
    return '<span class="badge badge-fail">Fail</span>';
  }

  function renderInspectorPreview(tok) {
    if (tok.type === "color") {
      const w = tok.contrastWhite != null ? tok.contrastWhite.toFixed(2) + ":1" : "—";
      const b = tok.contrastBlack != null ? tok.contrastBlack.toFixed(2) + ":1" : "—";
      return `
        <div class="inspector-preview-card">
          <div class="inspector-swatch"><div style="background:${escHtml(tok.cssValue)}"></div></div>
          <div class="contrast-grid">
            <div class="contrast-cell">
              <div class="contrast-head"><span class="contrast-surf"><span class="surf-dot" style="background:#ffffff"></span>Light</span>${contrastBadgeHtml(tok.contrastWhite)}</div>
              <div class="contrast-ratio">${w}</div>
            </div>
            <div class="contrast-cell">
              <div class="contrast-head"><span class="contrast-surf"><span class="surf-dot" style="background:#000000"></span>Dark</span>${contrastBadgeHtml(tok.contrastBlack)}</div>
              <div class="contrast-ratio">${b}</div>
            </div>
          </div>
        </div>`;
    }
    if (tok.type === "dimension") {
      const px = Math.max(4, Math.min(220, tok.dimensionPx || 16));
      return `
        <div class="inspector-preview-card">
          <div class="inspector-preview-stage">
            <div style="width:${px}px;height:14px;border-radius:4px;background:var(--accent)"></div>
            <div style="font-family:var(--mono);font-size:12px;color:var(--muted)">${escHtml(tok.cssValue)}</div>
          </div>
        </div>`;
    }
    if (tok.type === "shadow") {
      return `
        <div class="inspector-preview-card">
          <div class="inspector-preview-stage" style="background:#f4f4f5">
            <div style="width:128px;height:52px;border-radius:10px;background:#ffffff;border:1px solid rgba(15,23,42,0.06);box-shadow:${escHtml(tok.cssValue)}"></div>
          </div>
        </div>`;
    }
    if (tok.type === "typography" || tok.type === "fontFamily" || tok.type === "fontWeight") {
      const style = tok.specimenStyle || "font-size:20px;font-weight:600";
      return `
        <div class="inspector-preview-card">
          <div class="inspector-preview-stage" style="align-items:flex-start">
            <div style="${escHtml(style)}">The quick brown fox 0123</div>
          </div>
        </div>`;
    }
    if (tok.type === "gradient") {
      return `
        <div class="inspector-preview-card">
          <div class="inspector-swatch"><div style="background:${escHtml(tok.cssValue)}"></div></div>
          <div style="padding:10px 14px;border-top:1px solid var(--border);font-family:var(--mono);font-size:11.5px;color:var(--muted);word-break:break-word">${escHtml(tok.cssValue)}</div>
        </div>`;
    }
    if (tok.type === "duration" || tok.type === "cubicBezier" || tok.type === "transition") {
      const durMs = Math.max(1, Number(tok.durationMs != null ? tok.durationMs : 900));
      const delayMs = Math.max(0, Number(tok.delayMs != null ? tok.delayMs : 0));
      const ease = tok.timingFunction || (tok.type === "duration" ? "linear" : "ease-in-out");
      const showCompare = tok.type === "cubicBezier" || tok.type === "transition";
      const curveHtml = tok.bezierSvg
        ? `<div class="inspector-curve-wrap">${tok.bezierSvg}</div>`
        : "";
      const laneLabel = tok.type === "duration" ? `${durMs}ms` : escHtml(ease);
      const compareHtml = showCompare
        ? `<div class="motion-lane">
             <div class="motion-lane-head"><span>Linear reference</span><span>${durMs}ms</span></div>
             <div class="motion-stage-track motion-stage-track-ghost">
               <span class="motion-ghost-dot" id="insp-motion-ghost"></span>
             </div>
           </div>`
        : "";
      return `
        <div class="inspector-preview-card">
          <div class="motion-stage" id="insp-motion-stage" data-motion-kind="${escHtml(tok.type)}" data-dur="${durMs}" data-delay="${delayMs}" data-ease="${escHtml(ease)}">
            ${curveHtml}
            <div class="motion-lanes" id="insp-motion-lanes" title="Click to replay animation">
              <div class="motion-lane">
                <div class="motion-lane-head"><span>Token preview</span><span>${laneLabel}</span></div>
                <div class="motion-stage-track" id="insp-motion-track">
                  <span class="motion-live-fill" id="insp-motion-fill"></span>
                  <span class="motion-live-dot" id="insp-motion-dot"></span>
                </div>
              </div>
              ${compareHtml}
            </div>
            <div class="motion-controls">
              <span class="motion-spec">${escHtml(tok.cssValue)}</span>
              <button type="button" class="replay-btn" id="insp-motion-replay">▶ Replay</button>
            </div>
          </div>
        </div>`;
    }
    if (tok.type === "number") {
      const numVal = tok.numberValue != null ? tok.numberValue : Number(tok.cssValue);
      if (tok.numberKind === "lineHeight" && Number.isFinite(numVal)) {
        return `
          <div class="inspector-preview-card">
            <div class="inspector-preview-stage" style="align-items:stretch">
              <div class="lh-specimen-box">
                <p style="line-height:${numVal}">Design tokens align spacing, rhythm, and typographic cadence across every platform.</p>
              </div>
              <div style="font-family:var(--mono);font-size:11.5px;color:var(--muted);text-align:center">line-height: ${escHtml(tok.cssValue)}</div>
            </div>
          </div>`;
      }
      if (tok.numberKind === "opacity" && Number.isFinite(numVal)) {
        const pct = Math.round(Math.max(0, Math.min(1, numVal)) * 100);
        return `
          <div class="inspector-preview-card">
            <div class="inspector-swatch"><div style="background:var(--accent);opacity:${numVal}"></div></div>
            <div style="padding:10px 14px;border-top:1px solid var(--border);font-family:var(--mono);font-size:11.5px;color:var(--muted);text-align:center">${pct}% opacity (${escHtml(tok.cssValue)})</div>
          </div>`;
      }
      if (tok.numberKind === "zIndex") {
        return `
          <div class="inspector-preview-card">
            <div class="inspector-preview-stage">
              <div class="z-stack" aria-hidden="true">
                <div class="z-layer z-layer-1">base</div>
                <div class="z-layer z-layer-2">surface</div>
                <div class="z-layer z-layer-3">z: ${escHtml(tok.cssValue)}</div>
              </div>
              <div style="font-family:var(--mono);font-size:11.5px;color:var(--muted)">z-index: ${escHtml(tok.cssValue)}</div>
            </div>
          </div>`;
      }
      return `
        <div class="inspector-preview-card">
          <div class="inspector-preview-stage">
            <div class="num-hero">${escHtml(tok.cssValue)}</div>
            <div style="font-family:var(--mono);font-size:11.5px;color:var(--muted)">unitless number</div>
          </div>
        </div>`;
    }
    return `
      <div class="inspector-preview-card">
        <div class="inspector-preview-stage">
          <code style="font-family:var(--mono);font-size:13px">${escHtml(tok.cssValue)}</code>
        </div>
      </div>`;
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

    const dur = Math.max(1, Number(stage.dataset.dur || 600));
    const delay = Math.max(0, Number(stage.dataset.delay || 0));
    const ease = stage.dataset.ease || "ease-in-out";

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
        dot.style.transition = `transform ${dur}ms ${ease} ${delay}ms`;
        dot.style.transform = `translateX(${targetX}px)`;
        if (fill) {
          fill.style.transition = `width ${dur}ms ${ease} ${delay}ms`;
          fill.style.width = `${fillW}px`;
        }
        if (ghost) {
          ghost.style.transition = `transform ${dur}ms linear ${delay}ms`;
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

    const tabs = [
      ["css", "CSS"],
      ["tailwind", "TW v4"],
      ["ts", "TS"],
      ["rn", "RN"],
      ["swift", "Swift"],
      ["kotlin", "Kotlin"],
      ["flutter", "Flutter"],
      ["scss", "SCSS"],
    ];
    const snippets = tok.snippets || {};
    if (!snippets[activeSnippetTab]) activeSnippetTab = "css";

    const depHtml = tok.deprecated
      ? `<div class="badge badge-dep" style="align-self:flex-start">Deprecated${typeof tok.deprecated === "string" ? `: ${escHtml(tok.deprecated)}` : ""}</div>`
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
                   const sw =
                     ct.type === "color"
                       ? `<span class="mini-swatch" style="width:16px;height:16px;border-radius:4px"><span style="background:${escHtml(ct.cssValue)}"></span></span>`
                       : "";
                   return `<button type="button" class="ctx-compare-btn${cn === activeCtx ? " active" : ""}" data-switch-ctx="${escHtml(cn)}">
                     <span class="ctx-compare-left">${sw}${escHtml(cn)}</span>
                     <span class="ctx-compare-val">${escHtml(ct.hex || ct.cssValue)}</span>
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
      ${renderInspectorPreview(tok)}
      ${tok.description ? `<div class="insp-section"><div class="insp-label">Description</div><p class="insp-desc">${escHtml(tok.description)}</p></div>` : ""}
      <div class="insp-section">
        <div class="insp-label">Platform Usage</div>
        <div class="code-panel">
          <div class="code-tabs">
            ${tabs
              .map(
                ([id, lbl]) =>
                  `<button type="button" class="code-tab${id === activeSnippetTab ? " active" : ""}" data-snippet-tab="${id}">${lbl}</button>`,
              )
              .join("")}
          </div>
          <div class="code-body">
            <code id="insp-code">${escHtml(snippets[activeSnippetTab] || tok.cssVar)}</code>
            <button type="button" class="copy-btn" id="insp-copy">Copy</button>
          </div>
        </div>
      </div>
      ${ctxCompareHtml}
      <div class="insp-section">
        <div class="insp-label">Resolved Spec Properties</div>
        <div class="kv-list">
          <div class="kv-row"><span class="kv-k">CSS Variable</span><span class="kv-v">${escHtml(tok.cssVar)}</span></div>
          <div class="kv-row"><span class="kv-k">Value</span><span class="kv-v">${escHtml(tok.cssValue)}</span></div>
          ${tok.hex ? `<div class="kv-row"><span class="kv-k">sRGB Hex</span><span class="kv-v">${escHtml(tok.hex)}</span></div>` : ""}
          ${tok.colorSpace ? `<div class="kv-row"><span class="kv-k">Color Space</span><span class="kv-v">${escHtml(tok.colorSpace)}</span></div>` : ""}
          <div class="kv-row"><span class="kv-k">Blast Radius</span><span class="kv-v">${(tok.dependents || []).length} dependent${(tok.dependents || []).length === 1 ? "" : "s"}</span></div>
        </div>
      </div>
      ${aliasHtml}
      ${depsHtml}
    `;

    const closeBtn = document.getElementById("insp-close");
    if (closeBtn) closeBtn.addEventListener("click", () => inspector.classList.remove("open"));
    const copyBtn = document.getElementById("insp-copy");
    if (copyBtn) {
      copyBtn.addEventListener("click", () => {
        copyText(snippets[activeSnippetTab] || tok.cssVar, activeSnippetTab.toUpperCase());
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
          t.cssVar.toLowerCase().includes(term) ||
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
          t.type === "color"
            ? `<span class="mini-swatch" style="width:18px;height:18px;border-radius:4px"><span style="background:${escHtml(t.cssValue)}"></span></span>`
            : `<span class="type-dot dot-${escHtml(t.type)}"></span>`;
        return `<button type="button" class="cmd-item${idx === cmdIndex ? " active" : ""}" data-cmd-idx="${idx}">
          <span class="cmd-item-left">${swatch}<span class="cmd-item-path">${escHtml(t.path)}</span></span>
          <span class="cmd-item-val">${escHtml(t.cssValue)}</span>
        </button>`;
      })
      .join("");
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
