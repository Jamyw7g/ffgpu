// Shared entry point for in-browser .ff compilation and direct WebGPU calls.
// The compiler is the Rust front end compiled to WebAssembly, with no WASI imports.
import {loadFFGPU} from "./webgpu.mjs";
import {loadPicture, requestGraphicsDevice} from "./render.mjs";
import {loadScene} from "./scene.mjs";

const utf8 = new TextEncoder();
const decoder = new TextDecoder();

function bytes(value) {
  if (typeof value === "string") return utf8.encode(value);
  if (value instanceof ArrayBuffer) return new Uint8Array(value);
  if (ArrayBuffer.isView(value)) return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  throw new TypeError("Expected text, an ArrayBuffer or a typed array");
}

async function fetchBytes(url) {
  const res = await fetch(url);
  if (!res.ok) throw new Error("Could not read " + url + " (HTTP " + res.status + ")");
  return res.arrayBuffer();
}

export class Compiler {
  static async create({wasm, readBytes = fetchBytes} = {}) {
    const binary = wasm ?? await readBytes(new URL("./ffgpu.wasm", import.meta.url));
    const {instance} = await WebAssembly.instantiate(bytes(binary));
    return new Compiler(instance.exports, readBytes);
  }

  constructor(api, readBytes) {
    this.api = api;
    this.readBytes = readBytes;
  }

  async load(url, options) {
    return this.compile(decoder.decode(bytes(await this.readBytes(url))), options);
  }

  // No adapter or filesystem is required. Assets are supplied explicitly by the host.
  compile(source, {target = "webgpu", kind, size, aa, time, shapes, vectors, variants, cpp,
                   assets = {}, autoTune = false} = {}) {
    if (typeof source !== "string") throw new TypeError("Expected .ff source text");
    if (time !== undefined && !Number.isFinite(time)) throw new Error("Expected a finite time");
    const api = this.api;
    const entries = assets instanceof Map ? [...assets] : Object.entries(assets);
    const data = entries.map(([, value]) => bytes(value));
    const header = utf8.encode(JSON.stringify({
      source, target: Array.isArray(target) ? target.join(",") : target, kind, size, aa, time,
      shapes, vectors, variants, cpp, autoTune, assets: entries.map(([name], i) => [name, data[i].byteLength]),
    }));
    const length = data.reduce((n, b) => n + b.byteLength, 4 + header.byteLength);
    if (length > 512 * 1024 * 1024) throw new RangeError("Compiler input exceeds 512 MiB");
    const address = api.ffgpu_input(length);
    if (!address) throw new Error("Cannot allocate compiler input");
    const input = new Uint8Array(api.memory.buffer, address, length);
    new DataView(input.buffer, address).setUint32(0, header.byteLength, true);
    input.set(header, 4);
    let pos = 4 + header.byteLength;
    for (const b of data) {
      input.set(b, pos);
      pos += b.byteLength;
    }
    const start = api.ffgpu_translate();
    // Compilation can grow WASM memory. Take new views and copy the package once.
    const result = new Uint8Array(api.memory.buffer, start, api.ffgpu_length());
    const n = new DataView(result.buffer, start).getUint32(0, true);
    if (!n) throw new Error(decoder.decode(result.subarray(4)));
    const index = JSON.parse(decoder.decode(result.subarray(4, 4 + n)));
    const payload = result.slice(4 + n);
    const files = new Map();
    pos = 0;
    for (const [name, size] of index) {
      files.set(name, payload.subarray(pos, pos + size));
      pos += size;
    }
    const manifest = JSON.parse(decoder.decode(files.get("manifest.json")));
    return {manifest, files};
  }
}

export class Runtime {
  static async create(options = {}) {
    const compiler = options.compiler ?? await Compiler.create(options);
    let device = options.device;
    if (!device) {
      const gpu = options.gpu ?? globalThis.navigator?.gpu;
      if (!gpu) throw new Error("WebGPU is not available");
      device = await requestGraphicsDevice(await gpu.requestAdapter());
    }
    return new Runtime(compiler, device, !options.device);
  }

  constructor(compiler, device, owned = false) {
    this.compiler = compiler;
    this.device = device;
    this.owned = owned;
  }

  async load(url, options = {}) {
    const program = await this.compiler.load(url, {...options, target: "webgpu", autoTune: true});
    return this.prepare(program, options);
  }

  async prepare(source, options = {}) {
    if (!this.device) throw new Error("Runtime already destroyed");
    const program = typeof source === "string"
      ? this.compiler.compile(source, {...options, target: "webgpu", autoTune: true})
      : source;
    const {manifest, files} = program;
    if (!manifest.targets.includes("webgpu")) throw new Error("Compile with the webgpu target");
    // Use URL resolution only to address this package. It never fetches dependencies.
    const url = new URL("./manifest.json", import.meta.url);
    const read = key => {
      const name = key.pathname.split("/").pop();
      const data = files.get(name);
      if (!data) throw new Error("Missing resource " + name);
      return data;
    };
    const text = key => decoder.decode(read(key));
    switch (manifest.kind) {
      case "compute": return loadFFGPU(this.device, url, text);
      case "render": return loadPicture(this.device, url, text);
      case "scene": return loadScene(this.device, url, read, options);
      default: throw new Error("Unknown program kind");
    }
  }

  async run(source, inputs = {}, options = {}) {
    if (typeof source === "string") {
      const vectors = Object.entries(inputs).filter(([, x]) => x instanceof Float32Array);
      if (vectors.length) {
        options = {...options, vectors: Object.fromEntries(vectors.map(([k, x]) => [k, x.length]))};
      }
    }
    const image = inputs.image ?? inputs.image2;
    if (image && image.width && image.height && !options.size) {
      options = {...options, size: [image.width, image.height]};
    }
    const job = await this.prepare(source, options);
    try { return await job.run(inputs); }
    finally { job.destroy(); }
  }

  destroy() {
    if (this.owned) this.device?.destroy();
    this.device = null;
  }
}
