//! Sandboxed, fuel-metered WebAssembly plugin host implementing `kento_plugin_v1`.
//!
//! External plugins are pure `wasm32-unknown-unknown` modules exporting:
//! - `memory`: linear memory
//! - `kento_alloc(len: i32) -> i32`: allocate guest buffer
//! - `kento_generate(ptr: i32, len: i32) -> i64`: JSON request -> packed `(ptr << 32) | len` JSON response
//! - `kento_validate(ptr: i32, len: i32) -> i64`: optional validator entrypoint
//! - `kento_abi_version() -> i32`: optional ABI version check (must return `1`)
//!
//! No filesystem, network, clock, or environment imports are exposed to plugins, and every
//! invocation is bounded by deterministic `wasmi` instruction fuel.

use kento_core::{Diagnostic, DiagnosticCode, TokenGraph, TokenPath};
use kento_plugin::{
    GenerateContext, GeneratedFile, Generator, PLUGIN_ABI_VERSION, PluginError,
    PluginGenerateRequest, PluginGenerateResponse, PluginValidateRequest, PluginValidateResponse,
    Validator, unpack_ptr_len,
};
use kento_resolver::ResolvedToken;
use std::collections::BTreeMap;
use std::path::Path;
use wasmi::{Config as WasmiConfig, Engine, Linker, Module, Store};

/// Default per-invocation instruction fuel budget (50M instructions).
pub const DEFAULT_FUEL_LIMIT: u64 = 50_000_000;

/// Maximum response payload size accepted from a plugin (16 MiB).
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// A validated, compiled external WebAssembly plugin ready to execute in a fuel-bounded sandbox.
pub struct WasmPlugin {
    plugin_id: String,
    engine: Engine,
    module: Module,
    fuel_limit: u64,
}

impl WasmPlugin {
    /// Loads and validates a `.wasm` plugin file from disk.
    pub fn from_file(path: &Path) -> Result<Self, PluginError> {
        let plugin_id = path.display().to_string();
        let bytes = std::fs::read(path).map_err(|err| PluginError::Generation {
            plugin: plugin_id.clone(),
            message: format!("failed to read WASM plugin: {err}"),
        })?;
        Self::from_bytes(plugin_id, &bytes)
    }

    /// Compiles and validates raw `.wasm` module bytes.
    pub fn from_bytes(plugin_id: impl Into<String>, bytes: &[u8]) -> Result<Self, PluginError> {
        let plugin_id = plugin_id.into();
        let mut cfg = WasmiConfig::default();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg);

        let module = Module::new(&engine, bytes).map_err(|err| PluginError::AbiViolation {
            plugin: plugin_id.clone(),
            message: format!("invalid WebAssembly module: {err}"),
        })?;

        Ok(Self {
            plugin_id,
            engine,
            module,
            fuel_limit: DEFAULT_FUEL_LIMIT,
        })
    }

    /// Overrides the per-invocation instruction fuel limit.
    #[must_use]
    pub const fn with_fuel_limit(mut self, fuel_limit: u64) -> Self {
        self.fuel_limit = fuel_limit;
        self
    }

    /// Invokes a `kento_plugin_v1` JSON entrypoint (`kento_generate` or `kento_validate`).
    pub fn invoke_json(&self, entrypoint: &str, input_json: &[u8]) -> Result<Vec<u8>, PluginError> {
        let mut store = Store::new(&self.engine, ());
        store
            .set_fuel(self.fuel_limit)
            .map_err(|err| PluginError::Generation {
                plugin: self.plugin_id.clone(),
                message: format!("failed to set fuel: {err}"),
            })?;

        // Zero host imports granted: plugins run in a pure compute sandbox.
        let linker = Linker::<()>::new(&self.engine);
        let instance = linker
            .instantiate_and_start(&mut store, &self.module)
            .map_err(|err| self.map_trap(&err, "module instantiation failed"))?;

        // Optional ABI version check.
        if let Ok(abi_fn) = instance.get_typed_func::<(), i32>(&store, "kento_abi_version") {
            let version = abi_fn
                .call(&mut store, ())
                .map_err(|err| self.map_trap(&err, "kento_abi_version failed"))?;
            if version != PLUGIN_ABI_VERSION {
                return Err(PluginError::AbiViolation {
                    plugin: self.plugin_id.clone(),
                    message: format!(
                        "unsupported plugin ABI version {version}; host expects {PLUGIN_ABI_VERSION}"
                    ),
                });
            }
        }

        let memory =
            instance
                .get_memory(&store, "memory")
                .ok_or_else(|| PluginError::AbiViolation {
                    plugin: self.plugin_id.clone(),
                    message: "plugin must export linear 'memory'".to_owned(),
                })?;

        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "kento_alloc")
            .map_err(|err| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!("plugin missing 'kento_alloc(i32) -> i32': {err}"),
            })?;

        let entry = instance
            .get_typed_func::<(i32, i32), i64>(&store, entrypoint)
            .map_err(|err| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!("plugin missing '{entrypoint}(i32, i32) -> i64': {err}"),
            })?;

        let in_len_i32 =
            i32::try_from(input_json.len()).map_err(|_| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: "request JSON exceeds i32::MAX bytes".to_owned(),
            })?;

        let in_ptr = alloc
            .call(&mut store, in_len_i32)
            .map_err(|err| self.map_trap(&err, "kento_alloc trapped"))?;
        let in_ptr_usize = usize::try_from(in_ptr).map_err(|_| PluginError::AbiViolation {
            plugin: self.plugin_id.clone(),
            message: format!("kento_alloc returned negative pointer {in_ptr}"),
        })?;

        memory
            .write(&mut store, in_ptr_usize, input_json)
            .map_err(|err| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!("failed writing request into guest memory: {err}"),
            })?;

        let packed = entry
            .call(&mut store, (in_ptr, in_len_i32))
            .map_err(|err| self.map_trap(&err, &format!("{entrypoint} trapped")))?;

        let (out_ptr, out_len) = unpack_ptr_len(packed);
        let out_ptr_usize = out_ptr as usize;
        let out_len_usize = out_len as usize;

        if out_len_usize > MAX_RESPONSE_BYTES {
            return Err(PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!(
                    "plugin response length {out_len_usize} exceeds max {MAX_RESPONSE_BYTES}"
                ),
            });
        }

        let mut output = vec![0u8; out_len_usize];
        memory
            .read(&store, out_ptr_usize, &mut output)
            .map_err(|err| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!(
                    "plugin returned out-of-bounds memory slice ({out_ptr_usize}..{}): {err}",
                    out_ptr_usize.saturating_add(out_len_usize)
                ),
            })?;

        Ok(output)
    }

    fn map_trap(&self, err: &wasmi::Error, context: &str) -> PluginError {
        let msg = err.to_string();
        if msg.to_lowercase().contains("fuel") {
            PluginError::FuelExhausted {
                plugin: self.plugin_id.clone(),
                limit: self.fuel_limit,
            }
        } else {
            PluginError::Generation {
                plugin: self.plugin_id.clone(),
                message: format!("{context}: {msg}"),
            }
        }
    }
}

fn collect_dependencies(graph: &TokenGraph) -> BTreeMap<TokenPath, Vec<TokenPath>> {
    let mut deps = BTreeMap::new();
    for (path, _) in graph.iter() {
        if let Some(d) = graph.dependencies_of(path) {
            deps.insert(path.clone(), d.iter().cloned().collect());
        }
    }
    deps
}

impl Generator for WasmPlugin {
    fn name(&self) -> &'static str {
        "wasm"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let req = PluginGenerateRequest {
            abi_version: PLUGIN_ABI_VERSION,
            target: ctx.target.clone(),
            tokens: ctx.resolved.clone(),
            dependencies: collect_dependencies(ctx.graph),
        };
        let payload = serde_json::to_vec(&req).map_err(|err| PluginError::Generation {
            plugin: self.plugin_id.clone(),
            message: format!("failed to serialize plugin request: {err}"),
        })?;

        let raw_resp = self.invoke_json("kento_generate", &payload)?;
        let resp: PluginGenerateResponse =
            serde_json::from_slice(&raw_resp).map_err(|err| PluginError::AbiViolation {
                plugin: self.plugin_id.clone(),
                message: format!("invalid JSON from kento_generate: {err}"),
            })?;

        if let Some(err_msg) = resp.error {
            return Err(PluginError::Generation {
                plugin: self.plugin_id.clone(),
                message: err_msg,
            });
        }

        Ok(resp.files)
    }
}

impl Validator for WasmPlugin {
    fn name(&self) -> &'static str {
        "wasm"
    }

    fn validate(
        &self,
        graph: &TokenGraph,
        resolved: &BTreeMap<TokenPath, ResolvedToken>,
    ) -> Vec<Diagnostic> {
        let req = PluginValidateRequest {
            abi_version: PLUGIN_ABI_VERSION,
            tokens: resolved.clone(),
            dependencies: collect_dependencies(graph),
        };
        let Ok(payload) = serde_json::to_vec(&req) else {
            return vec![Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                format!(
                    "failed to serialize request for WASM validator '{}'",
                    self.plugin_id
                ),
            )];
        };

        let raw_resp = match self.invoke_json("kento_validate", &payload) {
            Ok(bytes) => bytes,
            Err(err) => {
                return vec![Diagnostic::error(
                    DiagnosticCode::InvalidResolver,
                    err.to_string(),
                )];
            }
        };

        match serde_json::from_slice::<PluginValidateResponse>(&raw_resp) {
            Ok(resp) => {
                let mut diags = resp.diagnostics;
                if let Some(err_msg) = resp.error {
                    diags.push(Diagnostic::error(
                        DiagnosticCode::InvalidResolver,
                        format!("WASM validator '{}' failed: {err_msg}", self.plugin_id),
                    ));
                }
                diags
            }
            Err(err) => vec![Diagnostic::error(
                DiagnosticCode::InvalidResolver,
                format!(
                    "invalid JSON from WASM validator '{}': {err}",
                    self.plugin_id
                ),
            )],
        }
    }
}
