/**
 * Kento Figma Plugin main sandbox controller.
 * Bridges Figma's `figma.variables` API with the offline `@tamesystems/kento` WASM UI.
 */

export async function exportLocalVariablesPayload(figmaApi) {
  const collections = await figmaApi.variables.getLocalVariableCollectionsAsync();
  const variables = await figmaApi.variables.getLocalVariablesAsync();

  const variableCollections = {};
  for (const col of collections) {
    variableCollections[col.id] = {
      id: col.id,
      name: col.name,
      defaultModeId: col.defaultModeId,
      modes: col.modes.map((m) => ({ modeId: m.modeId, name: m.name })),
    };
  }

  const variableMap = {};
  for (const v of variables) {
    variableMap[v.id] = {
      id: v.id,
      name: v.name,
      variableCollectionId: v.variableCollectionId,
      resolvedType: v.resolvedType,
      description: v.description || "",
      scopes: Array.isArray(v.scopes) ? v.scopes : [],
      valuesByMode: v.valuesByMode,
    };
  }

  return {
    meta: {
      variableCollections,
      variables: variableMap,
    },
  };
}

export async function importVariablesPayloadToFigma(figmaApi, payload) {
  const meta = payload?.meta;
  if (!meta || !meta.variableCollections || !meta.variables) {
    throw new Error("Expected Figma Variables payload with meta.variableCollections and meta.variables.");
  }

  const existingCols = await figmaApi.variables.getLocalVariableCollectionsAsync();
  const existingVars = await figmaApi.variables.getLocalVariablesAsync();

  const colByName = new Map(existingCols.map((c) => [c.name, c]));
  const colIdMap = new Map();
  const modeIdMap = new Map();

  let collectionsSynced = 0;
  for (const srcCol of Object.values(meta.variableCollections)) {
    let col = colByName.get(srcCol.name);
    if (!col) {
      col = figmaApi.variables.createVariableCollection(srcCol.name);
      colByName.set(srcCol.name, col);
    }
    colIdMap.set(srcCol.id, col);
    collectionsSynced++;

    const srcModes = Array.isArray(srcCol.modes) ? srcCol.modes : [];
    for (let i = 0; i < srcModes.length; i++) {
      const sm = srcModes[i];
      let targetMode = col.modes.find((m) => m.name === sm.name);
      if (!targetMode) {
        if (i === 0 && col.modes.length === 1 && col.modes[0].name === "Mode 1") {
          col.renameMode(col.modes[0].modeId, sm.name);
          targetMode = col.modes[0];
        } else {
          const newId = col.addMode(sm.name);
          targetMode = { modeId: newId, name: sm.name };
        }
      }
      modeIdMap.set(sm.modeId, targetMode.modeId);
    }
  }

  const varByKey = new Map(
    existingVars.map((v) => [`${v.variableCollectionId}::${v.name}`, v]),
  );
  const varIdMap = new Map();
  const srcVars = Object.values(meta.variables);

  // Pass 1: create or locate all variables so aliases can resolve in pass 2.
  for (const sv of srcVars) {
    const col = colIdMap.get(sv.variableCollectionId);
    if (!col) continue;
    const key = `${col.id}::${sv.name}`;
    let targetVar = varByKey.get(key);
    if (!targetVar) {
      targetVar = figmaApi.variables.createVariable(sv.name, col, sv.resolvedType);
      varByKey.set(key, targetVar);
    }
    if (typeof sv.description === "string") {
      targetVar.description = sv.description;
    }
    varIdMap.set(sv.id, targetVar);
  }

  // Pass 2: assign concrete values and VARIABLE_ALIAS bindings per mode.
  let variablesSynced = 0;
  for (const sv of srcVars) {
    const targetVar = varIdMap.get(sv.id);
    if (!targetVar || !sv.valuesByMode) continue;
    for (const [srcModeId, rawVal] of Object.entries(sv.valuesByMode)) {
      const targetModeId = modeIdMap.get(srcModeId);
      if (!targetModeId) continue;
      if (rawVal && typeof rawVal === "object" && rawVal.type === "VARIABLE_ALIAS") {
        const aliased = varIdMap.get(rawVal.id);
        if (aliased) {
          targetVar.setValueForMode(targetModeId, {
            type: "VARIABLE_ALIAS",
            id: aliased.id,
          });
        }
      } else {
        targetVar.setValueForMode(targetModeId, rawVal);
      }
    }
    variablesSynced++;
  }

  return { collectionsSynced, variablesSynced };
}

// Live Figma plugin entrypoint (guarded so Node unit tests can import the helpers above).
if (typeof figma !== "undefined" && typeof __html__ !== "undefined") {
  figma.showUI(__html__, { width: 460, height: 640, themeColors: true });

  figma.ui.onmessage = async (msg) => {
    try {
      if (msg.type === "pull-variables") {
        const payload = await exportLocalVariablesPayload(figma);
        figma.ui.postMessage({ type: "variables-pulled", payload });
      } else if (msg.type === "push-variables") {
        const summary = await importVariablesPayloadToFigma(figma, msg.payload);
        figma.notify(
          `Kento synced ${summary.variablesSynced} variable(s) across ${summary.collectionsSynced} collection(s).`,
        );
        figma.ui.postMessage({ type: "variables-pushed", summary });
      }
    } catch (err) {
      figma.ui.postMessage({
        type: "plugin-error",
        error: err instanceof Error ? err.message : String(err),
      });
    }
  };
}
