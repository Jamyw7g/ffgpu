// Validate the generated assets. This checks the packaged scripts and the WebGPU
// rendering path independently of DOM controls and canvas presentation.
import {strict as assert} from "node:assert";
import {execFileSync} from "node:child_process";
import {readFileSync,writeFileSync} from "node:fs";
import {loadPicture,requestGraphicsDevice} from "../runtime/render.mjs";

const html = readFileSync("out/ffgpu-render.html", "utf8");
const module = html.split('<script type="module">')[1].split("</script>")[0];
execFileSync(process.execPath, ["--input-type=module", "--check"], {input: module});
const {items, width, height} = JSON.parse(module.split("const bundle = ")[1].split(";\n")[0]);
assert.deepEqual(items.map(item => item.id), ["sunset","lens","poster","mono","ink","portrait"]);
for (const item of items) {
  const bytes = Buffer.from(item.png.split(",")[1], "base64");
  assert(bytes.equals(readFileSync("target/preview/" + item.id + "/reference.png")));
  assert.equal(item.source, readFileSync("examples/" + item.id + ".ff", "utf8"));
  assert.equal(bytes.readUInt32BE(16), width);
  assert.equal(bytes.readUInt32BE(20), height);
}
console.log("Preview JS and 6 embedded PNGs OK");
if (process.argv.includes("--assets")) process.exit(0);

const {globals,create} = await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis, globals);
const gpu = create([]);
const adapter = await gpu.requestAdapter();
const device = await requestGraphicsDevice(adapter);
try {
  const data = new Uint8ClampedArray(readFileSync("target/preview/sunset/input.rgba"));
  const image = {width, height, data};
  await Promise.all(items.map(async item => {
    const url = new URL("https://example.invalid/" + item.id + "/manifest.json");
    const session = await loadPicture(device, url, u => item.files[u.pathname.split("/").pop()]);
    const result = await session.run(item.id === "sunset" ? {} : {image});
    assert.equal(result.length, 4 * width * height);
    writeFileSync("target/preview/" + item.id + "/webgpu.rgba",result);
    session.destroy();
  }));
} finally { device.destroy(); }
