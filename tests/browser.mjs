// Build with scripts/build-browser. Use --offline for a CPU-only compiler test.
import {readFile, readdir, writeFile, mkdtemp, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {pathToFileURL} from "node:url";
import assert from "node:assert/strict";
import {Compiler, Runtime} from "../out/browser/ffgpu.mjs";

const compiler = await Compiler.create({readBytes:readFile});
const assets = {};
for (const name of await readdir("examples/models")) {
  if (!name.endsWith(".ff")) assets["models/" + name] = await readFile("examples/models/" + name);
}
const size = [137,79];
const x = new Float32Array([-3,-1,0,2,5]);
const affine = await compiler.load("examples/affine.ff", {target:"all"});
const ball = await compiler.load("examples/ball.ff", {target:"all",size});
assert.deepEqual(affine.manifest.targets, ["opengl","vulkan","d3d","metal","webgpu"]);
const native = compiler.compile("relu(x*2+1)",{shapes:{x:[5]},target:"all",cpp:"affine"});
for (const t of ["metal","vulkan","opengl","d3d"]) {
  const code = new TextDecoder().decode(native.files.get("affine."+t+".hpp"));
  assert(code.includes("namespace ff_affine::"+t) && code.includes("encode("));
}
assert(native.files.has("program.mjs"));
assert.throws(() => compiler.compile("0.5", {target:"metal",cpp:"../bad"}), /module name/);
assert.equal(ball.manifest.resolve.grid, 2);
assert.equal(ball.manifest.resolve.width,274);
assert.ok(ball.files.has("resolve.frag.metal"));
assert.throws(() => compiler.compile('draw("models/vase.glb")'), /Missing asset/);
assert.throws(() => compiler.compile('draw("../file.obj")'), /relative asset path/);
assert.throws(() => compiler.compile("relu(missing)"), /Unknown name/);
assert.throws(() => compiler.compile("rgb(u,v,0)", {aa:3}), /1, 4 or 16/);
assert.throws(() => compiler.compile("draw(sphere())", {size:[16384,1],aa:4}), /fewer samples/);
const packs = new Map();
for (const name of ["affine","gradient","ball","vase","tiles","boat","studio","wave"]) {
  const options = name === "affine" ? {} : {size};
  if (["vase","tiles","boat","studio"].includes(name)) options.assets = assets;
  const p = await compiler.load("examples/"+name+".ff", {...options,target:"all"});
  assert.deepEqual(p.manifest, JSON.parse(new TextDecoder().decode(p.files.get("manifest.json"))));
  assert.deepEqual(p.manifest.targets,affine.manifest.targets);
  assert(p.files.has("program.mjs"));
  const stages = p.manifest.stages ?? p.manifest.programs.flatMap(prog => prog.stages);
  for (const stage of stages) {
    assert.equal(stage.shaders.length,5);
    for (const shader of stage.shaders) assert(p.files.get(shader.file).length > 0);
  }
  packs.set(name,p);
}
// An earlier output must survive memory growth, errors and subsequent compilations.
assert.deepEqual(affine.files,packs.get("affine").files);
assert.deepEqual(ball.files,packs.get("ball").files);
console.log("WASM compiler passed for compute, pictures, scenes, GLB, glTF and OBJ on all five targets");

// Test the actual deployment boundary. Only exported files are placed next to
// program.mjs. Both jobs use the same adapter, source and dimensions.
async function comparePaths(gpu, name, inputs) {
  const dir = await mkdtemp(join(tmpdir(), "ffgpu-export-"));
  try {
    for (const [file, bytes] of packs.get(name).files) await writeFile(join(dir,file),bytes);
    const {load} = await import(pathToFileURL(join(dir,"program.mjs")).href);
    const job = await load(gpu.device, readFile);
    try {
      const source = await readFile("examples/"+name+".ff","utf8");
      const direct = await gpu.run(source,inputs,name === "affine" ? {} : {size});
      const native = await job.run(inputs);
      if (name === "ball") {
        assert.deepEqual(native.color,direct.color);
        assert.equal(native.depth.length,direct.depth.length);
        assert(native.depth.every((z,i)=>Math.abs(z-direct.depth[i])<=2e-5));
      } else assert.deepEqual(native,direct);
    } finally { job.destroy(); }
  } finally { await rm(dir,{recursive:true,force:true}); }
}

if (!process.argv.includes("--offline")) {
  const {globals,create} = await import(process.env.FFGPU_DAWN || "webgpu");
  Object.assign(globalThis,globals);
  const api = create([]);
  const gpu = await Runtime.create({compiler,gpu:api});
  const errors = [];
  gpu.device.addEventListener("uncapturederror", e => errors.push(e.error.message));
  try {
    await comparePaths(gpu,"affine",{x});
    await comparePaths(gpu,"gradient",{});
    await comparePaths(gpu,"ball",{});
    console.log("Direct and standalone WebGPU outputs matched");
    assert.deepEqual([...await gpu.run("relu([-3,-1,0,2,5]*2+1)")],[0,0,1,5,11]);
    const op = await gpu.load("examples/affine.ff");
    assert.deepEqual([...await op.run({x})],[0,0,1,5,11]);
    assert.deepEqual([...await op.run({x:new Float32Array([1,2,3,4,5])})],[3,5,7,9,11]);
    op.destroy();
    assert.deepEqual([...await gpu.run(affine,{x})],[0,0,1,5,11]);
    const v = await gpu.run("relu(x*2+1)",{x},{shapes:{x:[5]}});
    assert.deepEqual([...v],[0,0,1,5,11]);
    assert.deepEqual([...await gpu.run("relu(x*2+1)",{x})],[0,0,1,5,11]);
    const m = new Float32Array([-1,2,-3,4]);
    assert.deepEqual([...await gpu.run("x=input(2,2); x@x",{x:m})],[-5,6,-9,10]);
    assert.deepEqual([...await gpu.run("x@x",{x:m},{shapes:{x:[2,2]}})],[-5,6,-9,10]);
    await assert.rejects(gpu.run(affine,{x,other:x}), /Unused tensor/);
    await assert.rejects(gpu.run("x=input(2,3); x",{x:m}), /Expected 6/);
    const bytes = await gpu.run("rgb(u,v,.35)",{},{size});
    assert.equal(bytes.length,137*79*4);
    assert.deepEqual([...bytes.slice(0,4)],[1,2,89,255]);
    const gray = await gpu.run("gray(image)",{image:{width:137,height:79,data:bytes}});
    assert.equal(gray.length,bytes.length);
    assert.equal(gray[0],gray[2]);
    const scene = await gpu.prepare("draw(sphere(),rgb8(255,114,47))",{size});
    const ink = await gpu.prepare("invert(image)",{size});
    const filtered = await ink.run({image:scene.draw()});
    const frame = await scene.run();
    assert.equal(frame.depth.length,137*79);
    assert.ok(frame.depth[39*137+68] < 1);
    assert.equal(filtered[0],255-frame.color[0]);
    scene.setCamera([1,1,3],[0,0,0]);
    assert.notDeepEqual((await scene.run()).depth,frame.depth);
    ink.destroy();
    scene.destroy();
    for (const name of ["ball","vase","tiles","boat","studio","wave"]) {
      const frame = await gpu.run(packs.get(name));
      assert.equal(frame.color.length,bytes.length);
      assert.ok(frame.depth.some(z => z < 1));
    }
    await gpu.device.queue.onSubmittedWorkDone();
    assert.deepEqual(errors,[]);
    console.log("Direct .ff calls and in-memory packages passed on Dawn WebGPU");
  } finally {
    gpu.destroy();
  }
}
