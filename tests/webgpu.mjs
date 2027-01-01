// Use Dawn in Node, or import runtime/webgpu.mjs directly in a modern browser.
import {readFile} from "node:fs/promises";
import {pathToFileURL} from "node:url";
import {strict as assert} from "node:assert";
import {loadFFGPU} from "../runtime/webgpu.mjs";
const {globals, create} = await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis, globals);
const gpu = create([]);
const adapter = await gpu.requestAdapter();
const device = await adapter.requestDevice();
try {
  for (const path of process.argv.slice(2)) {
    const url = pathToFileURL(path + "/manifest.json");
    const read = u => readFile(u, "utf8");
    const spec = JSON.parse(await read(url));
    const session = await loadFFGPU(device, url, read);
    const inputs = {};
    for (const tensor of spec.inputs) {
      if (tensor.name) inputs[tensor.name] = new Float32Array(spec.slot_bytes[tensor.slot] / 4).fill(1);
    }
    const expected = JSON.parse(await read(new URL("expected.json", url)));
    assert.deepEqual(session.shape, expected.shape);
    for (let repeat = 0; repeat < 2; repeat++) {
      const result = await session.run(inputs);
      assert.equal(session.reports.length, spec.stages.length);
      session.reports.forEach((report, i) => {
        if (spec.stages[i].alternatives?.length) {
          assert.deepEqual(report.rejected, []);
          assert.equal(report.trials.length, 1 + spec.stages[i].alternatives.length);
          assert.equal(report.source, "wall_sync");
        }
      });
      assert.equal(result.length, expected.shape.reduce((a,b) => a*b, 1));
      expected.values.forEach((e, i) => assert.ok(Math.abs(result[i] - e) < 0.0002 + Math.abs(e) * 0.0003));
    }
    console.log("WebGPU OK", path);
    session.destroy();
  }
} finally {
  device.destroy();
}
