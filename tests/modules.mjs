// Load the three portable WebGPU packages without importing repository runtime code.
import {readFile} from "node:fs/promises";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
import {strict as assert} from "node:assert";
const {globals,create}=await import(process.env.FFGPU_DAWN || "webgpu");
Object.assign(globalThis,globals);
const gpu=create([]);
const adapter=await gpu.requestAdapter();
const device=await adapter.requestDevice();
const errors=[];
device.addEventListener("uncapturederror",e=>errors.push(e.error.message));
const base=process.argv[2] || "out/direct";
const jobs=[];
async function load(name) {
  const entry=pathToFileURL(resolve(base,name,"program.mjs"));
  const {load}=await import(entry.href);
  const job=await load(device,url=>readFile(url));
  jobs.push(job);
  return job;
}
try {
  const affine=await load("affine");
  assert.deepEqual([...await affine.run({x:new Float32Array([-3,-1,0,2,5])})],[0,0,1,5,11]);
  const gradient=await load("gradient");
  const bytes=await gradient.run();
  assert.equal(bytes.length,640*360*4);
  assert.deepEqual([...bytes.subarray(0,4)],[0,0,89,255]);
  const ball=await load("ball");
  const a=await ball.run();
  assert.equal(a.width,640);
  assert.equal(a.height,360);
  assert.equal(ball.samplesPerPixel,4);
  assert(Math.abs(a.depth[180*640+320]-.987536)<1e-5);
  await device.queue.onSubmittedWorkDone();
  assert.deepEqual(errors,[]);
  console.log("WebGPU packages passed without local compiler or runtime imports");
} finally {
  for (const job of jobs) job.destroy();
  device.destroy();
}
