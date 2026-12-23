// Zero-dependency JS/Browser/Node/Figma wrapper for pure-Blood `kento_wasm.wasm`.
const encoder = new TextEncoder();
const decoder = new TextDecoder();

export class BloodKentoWasm {
  constructor(wasmBytes) {
    const mod = new WebAssembly.Module(wasmBytes);
    this.imports = WebAssembly.Module.imports(mod);
    this.instance = new WebAssembly.Instance(mod, {});
    this.exports = this.instance.exports;
    if (typeof this.exports.__wasm_call_ctors === "function") {
      this.exports.__wasm_call_ctors();
    }
    this.outCap = 2 * 1024 * 1024;
    this.outPtr = this.exports.blood_alloc(this.outCap, 16) >>> 0;
  }

  call(requestObj) {
    const inBytes = encoder.encode(JSON.stringify(requestObj));
    const inPtr = this.exports.blood_alloc(inBytes.length, 16) >>> 0;
    new Uint8Array(this.exports.memory.buffer, inPtr, inBytes.length).set(inBytes);
    const written = this.exports.kento_call(inPtr, inBytes.length, this.outPtr, this.outCap) >>> 0;
    this.exports.blood_free(inPtr, inBytes.length);
    if (written === 0) {
      throw new Error("kento_wasm output exceeded 2 MiB scratch buffer");
    }
    const outSlice = new Uint8Array(this.exports.memory.buffer, this.outPtr, written);
    return JSON.parse(decoder.decode(outSlice));
  }

  compile(tokensJson, target = "css", opts = {}) {
    return this.call({
      op: "compile",
      tokens: typeof tokensJson === "string" ? tokensJson : JSON.stringify(tokensJson),
      target,
      strict: opts.strict ?? false,
      preserveReferences: opts.preserveReferences ?? true,
      gamutFallbacks: opts.gamutFallbacks ?? false,
    });
  }

  parseAndResolve(tokensJson, strict = true) {
    return this.call({
      op: "parseAndResolve",
      tokens: typeof tokensJson === "string" ? tokensJson : JSON.stringify(tokensJson),
      strict,
    });
  }

  fix(tokensJson) {
    return this.call({
      op: "fix",
      tokens: typeof tokensJson === "string" ? tokensJson : JSON.stringify(tokensJson),
    });
  }

  diff(baseJson, headJson) {
    return this.call({
      op: "diff",
      base: typeof baseJson === "string" ? baseJson : JSON.stringify(baseJson),
      head: typeof headJson === "string" ? headJson : JSON.stringify(headJson),
    });
  }

  importTokens(format, input) {
    return this.call({ op: "import", format, input });
  }
}
