// Only the compiler runs in this worker. Source and output never leave the page.
import {Compiler} from "./browser/ffgpu.mjs";

let compiler;
self.onmessage = async ({data: {source, target, name, graphics, run}}) => {
  try {
    compiler ??= await Compiler.create();
    const options = {target, autoTune: run};
    if (graphics) options.size = [640, 360];
    // Keep the header and C++ namespace compatible with the repository hosts.
    if (!run && target !== "webgpu") options.cpp = name ?? (graphics ? "demo" : "affine");
    const program = compiler.compile(source, options);
    const bytes = [...program.files.values()].reduce((n, file) => n + file.byteLength, 0);
    const buffers = program.manifest.slot_bytes?.reduce((s, n) => s + n, 0) ?? 0;
    if (bytes > 32 * 1024 * 1024 || (run && buffers > 64 * 1024 * 1024)) {
      self.postMessage({limit: true});
      return;
    }
    const unique = new Set([...program.files.values()].map(file => file.buffer));
    self.postMessage({program}, [...unique]);
  } catch (error) {
    if (error instanceof WebAssembly.RuntimeError) compiler = undefined;
    self.postMessage({error: error.message});
  }
};
