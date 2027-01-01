// Check the generated HTML module, payloads and shader execution without a DOM.
import {strict as assert} from "node:assert";
import {execFileSync} from "node:child_process";
import {readFileSync} from "node:fs";
import {gunzipSync} from "node:zlib";
import {loadPicture,requestGraphicsDevice} from "../runtime/render.mjs";
import {loadScene} from "../runtime/scene.mjs";

const html=readFileSync("out/ffgpu-scene.html","utf8");
const script=html.split('<script type="module">')[1].split("</script>")[0];
execFileSync(process.execPath,["--input-type=module","--check"],{input:script});
assert(script.includes(readFileSync("runtime/scene.mjs","utf8")));
assert(script.includes(readFileSync("runtime/render.mjs","utf8")));
const {items,width,height,inkProgram}=JSON.parse(script.split("const bundle = ")[1].split(";\n")[0]);
assert.deepEqual([width,height],[1920,1152]);
assert.deepEqual(items.map(x=>x.id),["studio","wave","tiles","boat","paint","transparency"]);
const decode=str=>Buffer.from(str,"base64");
assert.equal(inkProgram.source,readFileSync("examples/ink.ff","utf8"));
for (const [file,code] of Object.entries(inkProgram.files)) assert.equal(code,readFileSync("target/scene-preview/ink/"+file,"utf8"));
for (const item of items) {
  const dir="target/scene-preview/"+item.id+"/";
  assert.equal(item.source,readFileSync("examples/"+item.id+".ff","utf8"));
  for (const mode of ["color","depth","ink"]) {
    const png=decode(item[mode].split(",")[1]);
    assert(png.equals(readFileSync(dir+mode+".png")));
    assert.equal(png.readUInt32BE(16),width);
    assert.equal(png.readUInt32BE(20),height);
  }
  item.files=JSON.parse(gunzipSync(decode(item.archive)));
  for (const [k,v] of Object.entries(item.files)) assert(decode(v).equals(readFileSync(dir+k)));
  const spec=JSON.parse(decode(item.files["manifest.json"]));
  assert.deepEqual(item.stats,spec.stats);
  assert.equal(spec.samples_per_pixel,4);
  assert.equal(spec.resolve.grid,2);
  assert.deepEqual(item.stats.raster_size,[width*2,height*2]);
  for (const stage of spec.resolve.stages) assert(item.files[stage.shaders[0].file]);
}
console.log("Scene module, 6 archives, ink filter and 18 PNGs OK");
if (process.argv.includes("--assets")) process.exit(0);

const {globals,create}=await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis,globals);
const gpu=create([]);
const adapter=await gpu.requestAdapter();
const device=await requestGraphicsDevice(adapter);
const errors=[];
device.addEventListener("uncapturederror",e=>errors.push(e.error.message));
try {
  const ink=await loadPicture(device,"https://bundle.invalid/manifest.json",u=>inkProgram.files[u.pathname.slice(1)]);
  for (const item of items) {
    const read=u=>decode(item.files[u.pathname.slice(1)]);
    const state=await loadScene(device,"https://bundle.invalid/manifest.json",read);
    assert.equal(state.samplesPerPixel,4);
    const a=await state.run();
    assert.equal(a.depth.length,width*height);
    assert.equal(a.color.length,width*height*4);
    state.setAntialias(false);
    const off=await state.run();
    assert.notDeepEqual(off.color,a.color);
    state.setAntialias(true);
    const on=await state.run();
    assert.deepEqual(on.color,a.color);
    assert.deepEqual(on.depth,a.depth);
    const resident=await ink.run({image:state.draw()});
    const copied=await ink.run({image:{width,height,data:a.color}});
    assert.deepEqual(resident,copied);
    assert.notDeepEqual(resident,a.color);
    const {eye,target}=state.camera;
    state.setTime(.42);
    state.setCamera([eye[0]+1.1,eye[1]+.2,eye[2]],target);
    const b=await state.run();
    assert.notDeepEqual(b.color,a.color);
    assert.notDeepEqual(b.depth,a.depth);
    console.log(item.id, "WebGPU OK");
    state.destroy();
    assert.deepEqual(errors,[]);
  }
  ink.destroy();
} finally {device.destroy();}
