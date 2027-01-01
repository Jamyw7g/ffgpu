import {readFile} from "node:fs/promises";
import {pathToFileURL} from "node:url";
import {strict as assert} from "node:assert";
import {requestGraphicsDevice} from "../runtime/render.mjs";
import {loadScene} from "../runtime/scene.mjs";

const {globals, create} = await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis,globals);
const gpu = create([]);
const adapter = await gpu.requestAdapter();
assert(adapter, "No WebGPU adapter");
const device = await requestGraphicsDevice(adapter);
assert(process.argv.length>2,"Pass scene fixture directories");
const errors = [];
device.addEventListener("uncapturederror", event => errors.push(event.error.message));

function compare(path, result, color, depth) {
  assert.equal(result.color.length,color.length);
  assert.equal(result.depth.length,depth.length);
  let nc=0,nd=0,mae=0;
  for (let i=0; i<depth.length; ++i) {
    let e=0;
    for (let k=4*i; k<4*i+4; k++) {
      const delta=Math.abs(color[k]-result.color[k]);
      e=Math.max(e,delta);
      mae+=delta;
    }
    nc+=Number(e>3);
    assert(Number.isFinite(result.depth[i]) && result.depth[i]>=0 && result.depth[i]<=1);
    nd+=Number(Math.abs(depth[i]-result.depth[i])>2e-5);
  }
  mae/=color.length;
  console.log("WebGPU",path,"color="+nc,"depth="+nd,"mean="+mae.toFixed(5));
  assert(nc<=depth.length*.005 && nd<=depth.length*.005 && mae<=1,path);
}
try {
  for (const path of process.argv.slice(2)) {
    const url=pathToFileURL(path+"/manifest.json");
    const data=async name=>readFile(new URL(name,url));
    const color=await data("expected.rgba");
    const buf=await data("expected.depth");
    const depth=new Float32Array(Uint8Array.from(buf).buffer);
    const session=await loadScene(device,url,u=>readFile(u));
    const manifest=JSON.parse(await readFile(url,"utf8"));
    assert.equal(session.initialTime,manifest.time);
    assert.equal(session.animated,manifest.animated ?? true);
    const spec=JSON.parse(await data("manifest.json"));
    if (spec.programs.some(p=>p.generic)) {
      assert.equal(session.report.source,"measured_gpu_checked");
      assert.equal(session.report.trials.length,2);
      assert.deepEqual(session.report.rejected,[]);
    }
    const dest=device.createTexture({size:[session.width,session.height],format:"rgba8unorm",
      usage:GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC});
    assert.equal(session.draw(dest),dest);
    assert.equal(session.draw(),session.color);
    assert.throws(()=>session.setTime(NaN));
    assert.throws(()=>session.setCamera([0,0,0],[0,0,0]));
    const pending=session.run();
    await assert.rejects(session.run());
    const first=await pending;
    compare(path,first,color,depth);
    const {eye,target}=session.camera;
    session.setTime(.36);
    session.setCamera(eye,target);
    const rerun=await session.run();
    compare("updated "+path,rerun,color,depth);
    if (/wave$|paint$/.test(path)) {
      session.setTime(2.1);
      const moved=await session.run();
      assert.notDeepEqual(moved.color,first.color);
    }
    if (/tiles$|transparency$/.test(path)) {
      session.setCamera([-1.26,.7,3.8],[0,0,0]);
      const moved=await session.run();
      assert.notDeepEqual(moved.color,first.color);
    }
    dest.destroy();
    session.destroy();
    session.destroy();
    assert.throws(()=>session.draw());
    assert.deepEqual(errors,[]);
  }
  await device.queue.onSubmittedWorkDone();
  assert.deepEqual(errors,[]);
} finally { device.destroy(); }
