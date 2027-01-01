// Serve the repository root over localhost or HTTPS. No Node imports or test framework.
import {Runtime} from "../out/browser/ffgpu.mjs";

const here = path => new URL("../" + path, import.meta.url);
const size = [640, 360];
function check(condition, message) {
  if (!condition) throw new Error(message);
}
function equal(a, b, tolerance = 0) {
  return a.length === b.length && a.every((v, i) => Math.abs(v - b[i]) <= tolerance);
}

// Direct calls compile the .ff source in the browser. Each independent package reads
// its own manifest, shaders and assets. Both paths use the same browser device.
export async function checkWebGPU() {
  check(globalThis.isSecureContext, "Serve over localhost or HTTPS");
  check(navigator.gpu, "WebGPU is unavailable");
  const adapter = await navigator.gpu.requestAdapter();
  check(adapter, "No WebGPU adapter");
  const device = await adapter.requestDevice();
  const errors = [];
  device.addEventListener("uncapturederror", event => errors.push(event.error.message));
  const results = [];
  try {
    const runtime = await Runtime.create({device});
    try {
      for (const name of ["affine", "gradient", "ball"]) {
        const inputs = name === "affine" ? {x:new Float32Array([-3,-1,0,2,5])} : {};
        const job = await runtime.load(here(`examples/${name}.ff`), name === "affine" ? {} : {size});
        try {
          const direct = await job.run(inputs);
          const {load} = await import(here(`out/direct/${name}/program.mjs`).href);
          const standalone = await load(device);
          try {
            const exported = await standalone.run(inputs);
            if (name === "affine") {
              check(equal(direct, [0,0,1,5,11]) && equal(direct, exported), "Tensor mismatch");
              results.push({name, values:Array.from(direct)});
            } else if (name === "gradient") {
              check(direct.length === 640*360*4 && equal(direct.slice(0,4),[0,0,89,255],1), "Bad image");
              check(equal(direct,exported,1), "Image mismatch");
              results.push({name, bytes:direct.length});
            } else {
              const center = direct.depth[180*640+320];
              check(direct.width === 640 && direct.height === 360 && direct.depth.length === 640*360,
                    "Bad scene dimensions");
              check(Math.abs(center - 0.987536) < 1e-5, "Bad center depth");
              check(equal(direct.color,exported.color,1), "Scene color mismatch");
              check(equal(direct.depth,exported.depth,2e-5), "Depth mismatch");
              results.push({name, centerDepth:center});
            }
          } finally { standalone.destroy(); }
        } finally { job.destroy(); }
      }
      await device.queue.onSubmittedWorkDone();
      check(!errors.length, errors.join("\n"));
      return {vendor:adapter.info?.vendor, architecture:adapter.info?.architecture,
              fallback:adapter.info?.isFallbackAdapter, results};
    } finally { runtime.destroy(); }
  } finally { device.destroy(); }
}

async function readBytes(url) {
  const response = await fetch(url);
  check(response.ok, "Missing reference file " + url);
  return response.arrayBuffer();
}

function compareCPU(name, kind, actual, expected) {
  if (kind === "compute") {
    const ref = expected.values;
    check(actual.length === ref.length, name + " tensor length");
    let max_abs = 0;
    for (let i = 0; i < ref.length; i++) {
      const delta = Math.abs(actual[i] - ref[i]);
      if (!(delta <= .0002 + .0003 * Math.abs(ref[i]))) throw new Error(name + " tensor mismatch at " + i);
      max_abs = Math.max(max_abs, delta);
    }
    return {max_abs};
  }
  const color = kind === "scene" ? actual.color : actual;
  check(color.length === expected.color.length, name + " image length");
  const pixels = color.length / 4;
  let max_channel_error = 0, color_mismatches = 0, sum = 0;
  for (let i = 0; i < color.length; i += 4) {
    let diff = 0;
    for (let j = i; j < i + 4; j++) {
      const delta = Math.abs(color[j] - expected.color[j]);
      diff = Math.max(diff, delta);
      sum += delta;
    }
    max_channel_error = Math.max(max_channel_error, diff);
    if (diff > 3) color_mismatches++;
  }
  if (kind === "render") {
    check(max_channel_error <= 2, name + " image channel error " + max_channel_error);
    return {max_channel_error};
  }
  const mean_channel_error = sum / color.length;
  let depth_mismatches = 0, max_depth_error = 0;
  check(actual.depth.length === pixels && expected.depth.length === pixels, name + " depth length");
  for (let i = 0; i < pixels; i++) {
    const z = actual.depth[i];
    if (!(z >= 0 && z <= 1)) throw new Error(name + " invalid depth at " + i);
    const delta = Math.abs(z - expected.depth[i]);
    max_depth_error = Math.max(max_depth_error, delta);
    if (delta > .00002) depth_mismatches++;
  }
  check(color_mismatches <= pixels / 200 && depth_mismatches <= pixels / 200 && mean_channel_error <= 1,
    name + " color outliers " + color_mismatches + ", depth outliers " + depth_mismatches);
  return {pixels, color_mismatches, depth_mismatches, max_channel_error, mean_channel_error, max_depth_error};
}

// The lightweight mode works in the browser bundle alone. To compare both paths with the
// independent CPU evaluator first generate reference files with tests/example_exports.rs.
export async function checkExamples({compare = false} = {}) {
  const index = compare ? "target/example-exports/index.json" : "docs/compatibility-m4-pro.json";
  const response = await fetch(here(index));
  check(response.ok, "Missing example index " + index);
  const suite = await response.json();
  const inputs = compare ? suite.examples : suite.inputs;
  check(inputs && Object.keys(inputs).length, "Empty example suite");
  const assets = {};
  for (const file of ["normal.png","orm.png","pattern.png","skiff.mtl","skiff.obj","tiles.gltf","vase.glb"]) {
    assets["models/" + file] = new Uint8Array(await readBytes(here("examples/models/" + file)));
  }
  const [width, height] = compare ? suite.size : [321, 197];
  const runtime = await Runtime.create();
  const errors = [], passed = {compute:[], render:[], scene:[]}, comparisons = {};
  runtime.device.addEventListener("uncapturederror", event=>errors.push(event.error.message));
  try {
    for (const [name, {kind}] of Object.entries(inputs)) {
      const path = file => here("target/example-exports/" + name + "/" + file);
      const options = kind === "compute" ? {} : {size:[width,height]};
      if (kind === "scene") Object.assign(options, {aa:4, assets});
      const compiled = await runtime.compiler.load(here("examples/" + name + ".ff"), options);
      const spec = compiled.manifest;
      check(spec.kind === kind, "Wrong program kind for " + name);
      const args = {};
      for (const input of spec.inputs ?? []) {
        if (input.name === undefined) continue;
        if (kind === "compute") {
          const count = input.shape.reduce((n,d)=>n*d,1);
          const v = compare ? new Float32Array(await readBytes(path("input-" + input.slot + ".f32")))
            : Float32Array.from({length:count}, (_,i)=>(i%37-18)/37);
          check(v.length === count, name + " input length");
          args[input.name] = v;
        } else {
          const data = compare ? new Uint8Array(await readBytes(path("input-" + input.binding + ".rgba")))
            : Uint8Array.from({length:width*height*4}, (_,i)=>i%4===3 ? 255 : (i + input.binding*97)%256);
          args[input.name] = {width,height,data};
        }
      }
      const output = await runtime.run(compiled,args);
      if (kind === "compute") {
        check(output.byteLength===spec.output.bytes && output.every(Number.isFinite), "Bad tensor " + name);
      } else if (kind === "render") {
        check(output.length===width*height*4, "Bad picture " + name);
      } else {
        check(output.color.length===width*height*4 && output.depth.length===width*height &&
              output.depth.every(z=>z>=0 && z<=1), "Bad scene " + name);
      }
      if (compare) {
        const ref = kind === "compute"
          ? {values:new Float32Array(await readBytes(path("expected.f32")))}
          : {color:new Uint8Array(await readBytes(path("expected.rgba")))};
        if (kind === "scene") ref.depth = new Float32Array(await readBytes(path("expected.depth")));
        const direct = compareCPU(name + " direct", kind, output, ref);
        const {load} = await import(path("program.mjs").href);
        const module = await load(runtime.device);
        try {
          const exported = compareCPU(name + " exported", kind, await module.run(args), ref);
          comparisons[name] = {kind, direct, exported};
        } finally { module.destroy(); }
      }
      check(!errors.length, name + " " + errors.join("\n"));
      passed[kind].push(name);
    }
    await runtime.device.queue.onSubmittedWorkDone();
    check(!errors.length, errors.join("\n"));
    return compare ? {version:suite.version, size:suite.size, passed, comparisons} : passed;
  } finally { runtime.destroy(); }
}
