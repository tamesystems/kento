# Security Policy

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities.

Instead, report vulnerabilities privately through [GitHub Security Advisories](https://github.com/tamesystems/kento/security/advisories/new) on `tamesystems/kento`. Include:

- Affected crate, CLI command, or package version
- Minimal reproduction input (e.g. `.tokens.json`, `.resolver.json`, or `.wasm` module)
- Expected vs. actual impact

We aim to acknowledge reports within 48 hours and coordinate a fix before public disclosure.

## External WebAssembly Plugin Security Model

Kento's external plugin host (`kento-plugin-wasm`, powered by `wasmi`) executes `.wasm` generators and validators under strict defense-in-depth guarantees:

1. **Zero Host Imports:** Plugins receive no filesystem, network, clock, environment, or WASI capabilities. Communication occurs solely via JSON across linear memory (`kento_plugin_v1`).
2. **Deterministic Fuel Metering:** Every plugin invocation is bounded by an instruction fuel budget (`DEFAULT_FUEL_LIMIT = 50_000_000`) to prevent infinite loops and CPU denial-of-service.
3. **Bounded Memory & Payload Size:** Plugin responses are bounds-checked against guest linear memory and capped at `MAX_RESPONSE_BYTES` (16 MiB).
4. **SHA-256 Integrity Pinning:** Projects can pin external `.wasm` plugins using `sha256 = "<hex>"`, `[validation.checksums]`, or inline `path@sha256:<hex>`, verified prior to module instantiation. Use `kento plugin hash` and `kento plugin verify` in CI.
5. **Bounded Parser/Resolver Recursion:** JSON traversal, `$extends` expansion, and `.resolver.json` `$ref` resolution enforce strict recursion limits to prevent stack exhaustion on adversarial inputs.
