import {readFile} from "node:fs/promises";
import {pathToFileURL} from "node:url";
import {strict as assert} from "node:assert";
import {loadPicture,requestGraphicsDevice} from "../runtime/render.mjs";

const {globals, create} = await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis, globals);
const gpu = create([]);
const adapter = await gpu.requestAdapter();
const device = await requestGraphicsDevice(adapter);
assert(process.argv.length > 2);
try {
  for (const path of process.argv.slice(2)) {
    const url = pathToFileURL(path + "/manifest.json");
    const read = u => readFile(u, "utf8");
    const session = await loadPicture(device, url, read);
    const meta = JSON.parse(await read(new URL("images.json", url)));
    const images = {};
    for (const [i, {file, width, height}] of meta.entries()) {
      const data = await readFile(new URL(file, url));
      images[session.inputs[i]] = {width, height, data};
    }
    const expected = await readFile(new URL("expected.rgba", url));
    const test = async input => {
      const result = await session.run(input);
      assert.equal(result.length, expected.length);
      let max = 0;
      for (let i = 0; i < result.length; ++i) max = Math.max(max, Math.abs(result[i] - expected[i]));
      assert.ok(max <= 2, path + " maximum channel difference " + max);
      return max;
    };
    const dest = device.createTexture({size: [session.width, session.height],
      format: "rgba8unorm", usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC});
    assert.equal(session.draw(images, dest), dest);
    const delta = await test(images);
    const raw = {};
    for (const [name, {width, height, data}] of Object.entries(images)) {
      const size = [width, height];
      const texture = device.createTexture({size, format: "rgba8unorm",
        usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST});
      device.queue.writeTexture({texture}, data, {bytesPerRow: width * 4}, size);
      raw[name] = texture;
    }
    assert.equal(await test(raw), delta);
    assert.throws(() => session.draw({extra: null}));
    if (meta.length) await assert.rejects(session.run({}));
    session.destroy();
    assert.throws(() => session.draw(images));
    dest.destroy();
    for (const tex of Object.values(raw)) tex.destroy();
    console.log("WebGPU OK", path, "max=" + delta);
  }
} finally { device.destroy(); }
