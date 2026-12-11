import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import * as kento from "../../../packages/kento/src/node.mjs";
import {
  exportLocalVariablesPayload,
  importVariablesPayloadToFigma,
} from "../src/code.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const pluginDir = path.resolve(__dirname, "..");

function createMockFigma() {
  let seq = 1;
  const collections = [];
  const variables = [];

  return {
    variables: {
      async getLocalVariableCollectionsAsync() {
        return collections;
      },
      async getLocalVariablesAsync() {
        return variables;
      },
      createVariableCollection(name) {
        const col = {
          id: `col:${seq++}`,
          name,
          defaultModeId: `mode:${seq}`,
          modes: [{ modeId: `mode:${seq++}`, name: "Mode 1" }],
          renameMode(modeId, newName) {
            const m = this.modes.find((x) => x.modeId === modeId);
            if (m) m.name = newName;
          },
          addMode(modeName) {
            const id = `mode:${seq++}`;
            this.modes.push({ modeId: id, name: modeName });
            return id;
          },
        };
        collections.push(col);
        return col;
      },
      createVariable(name, col, resolvedType) {
        const v = {
          id: `var:${seq++}`,
          name,
          variableCollectionId: col.id,
          resolvedType,
          description: "",
          scopes: [],
          valuesByMode: {},
          setValueForMode(modeId, val) {
            this.valuesByMode[modeId] = val;
          },
        };
        variables.push(v);
        return v;
      },
    },
  };
}

test("Figma plugin round-trips DTCG 2025.10 -> Figma Variables -> DTCG 2025.10", async () => {
  const dtcg = {
    color: {
      $type: "color",
      brand: {
        primary: {
          $value: {
            colorSpace: "srgb",
            components: [0.91, 0.27, 0.235],
            hex: "#e8453c",
          },
        },
      },
      button: {
        bg: { $value: "{color.brand.primary}" },
      },
    },
    spacing: {
      $type: "dimension",
      md: { $value: { value: 16, unit: "px" } },
    },
  };

  // 1. Export DTCG -> Figma Variables payload via Kento WASM
  const exported = kento.exportFigma(dtcg, { preserveReferences: true });
  assert.equal(exported.ok, true);
  const payload = JSON.parse(exported.output);

  // 2. Push into mock Figma sandbox
  const mockFigma = createMockFigma();
  const pushSummary = await importVariablesPayloadToFigma(mockFigma, payload);
  assert.equal(pushSummary.collectionsSynced, 1);
  assert.equal(pushSummary.variablesSynced, 3);

  // 3. Pull back from mock Figma sandbox -> Kento WASM importFigma
  const pulled = await exportLocalVariablesPayload(mockFigma);
  const reimported = kento.importFigma(pulled);
  assert.equal(reimported.ok, true);
  assert.equal(reimported.token_count, 3);

  const tokenFile = Object.entries(reimported.files).find(([k]) =>
    k.endsWith(".tokens.json"),
  );
  assert.ok(tokenFile, "expected generated .tokens.json");
  const resolved = kento.parseAndResolve(tokenFile[1], { strict: true });
  assert.equal(resolved.ok, true);
  assert.equal(resolved.tokens["spacing.md"].value.value, 16);
});

test("Built offline Figma plugin dist artifacts exist and contain inline WASM", () => {
  const codePath = path.join(pluginDir, "dist/code.js");
  const uiPath = path.join(pluginDir, "dist/ui.html");
  assert.equal(existsSync(codePath), true);
  assert.equal(existsSync(uiPath), true);
  assert.ok(!readFileSync(codePath, "utf8").includes("export async function"));
  assert.ok(readFileSync(uiPath, "utf8").includes("initFromBytes(bytes)"));
});
