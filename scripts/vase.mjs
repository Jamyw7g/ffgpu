// A ceramic vessel built by revolving the profile below. No external model assets.
// Run "ffgpu run examples/models/glaze.ff --size 1536x768 -o examples/models/glaze.png" first.
import {readFile, writeFile} from "node:fs/promises";
const root = new URL("../examples/models/", import.meta.url);
const glaze = await readFile(new URL("glaze.png", root));
const pieces = [];
let length = 0;
const doc = {
  asset: {version: "2.0", generator: "FFGPU ceramics example"},
  scene: 0, scenes: [{nodes: [0]}],
  nodes: [{name: "Porcelain", children: [1, 2, 3]}, {mesh: 0}, {mesh: 1}, {mesh: 2}],
  meshes: [], bufferViews: [], accessors: [], buffers: [],
  materials: [
    {name: "Horizon glaze", pbrMetallicRoughness: {
      metallicFactor: 0.02, roughnessFactor: 0.32, baseColorTexture: {index: 0}
    }},
    {name: "Fired interior", pbrMetallicRoughness: {
      baseColorFactor: [0.028, 0.043, 0.049, 1], metallicFactor: 0, roughnessFactor: 0.61
    }},
    {name: "Brass lip", pbrMetallicRoughness: {
      baseColorFactor: [0.92, 0.48, 0.095, 1], metallicFactor: 0.8, roughnessFactor: 0.215
    }},
  ],
  textures: [{source: 0}], images: []
};
function view(bytes) {
  const byteOffset = length, byteLength = bytes.byteLength;
  const pad = (4 - byteLength % 4) % 4;
  pieces.push(bytes, Buffer.alloc(pad));
  length += byteLength + pad;
  return doc.bufferViews.push({buffer: 0, byteOffset, byteLength}) - 1;
}
function accessor(values, lanes, limits = {}) {
  const data = lanes === 1 ? new Uint16Array(values) : new Float32Array(values);
  const bufferView = view(Buffer.from(data.buffer));
  const count = values.length / lanes;
  return doc.accessors.push({bufferView, componentType: lanes === 1 ? 5123 : 5126,
    count, type: lanes === 1 ? "SCALAR" : "VEC" + lanes, ...limits}) - 1;
}
function lathe(name, material, controls, steps = 4, cols = 112) {
  const samples = [];
  for (let i = 0; i < controls.length - 1; ++i) {
    const p = j => controls[Math.max(0, Math.min(controls.length - 1, j))];
    const [a,b,c,d] = [p(i-1), p(i), p(i+1), p(i+2)];
    for (let j = 0; j < steps; ++j) {
      const t = j / steps;
      samples.push([0,1].map(k => b[k] + t*.5*((c[k]-a[k]) +
        t*((2*a[k]-5*b[k]+4*c[k]-d[k]) + t*(3*(b[k]-c[k])+d[k]-a[k])))));
    }
  }
  samples.push(controls.at(-1));
  const xyz = [], normals = [], uv = [], triangles = [];
  let min = [Infinity,Infinity,Infinity], max = min.map(x => -x);
  for (const [i,[radius,y]] of samples.entries()) {
    const a = samples[Math.max(0, i-1)], b = samples[Math.min(samples.length-1, i+1)];
    const dy = b[1]-a[1], dr = b[0]-a[0], len = Math.hypot(dy,dr);
    for (let j = 0; j <= cols; ++j) {
      const u = j/cols, angle = 2*Math.PI*(u-.5);
      const x = Math.sin(angle), z = Math.cos(angle);
      const position = [x*radius, y-1, z*radius].map(Math.fround);
      min = min.map((m,k) => Math.min(m,position[k]));
      max = max.map((m,k) => Math.max(m,position[k]));
      xyz.push(...position);
      normals.push(dy*x/len, -dr/len, dy*z/len);
      uv.push(u, Math.max(.004,Math.min(.996,1-y*.5)));
      if (i && j) {
        const v = i*(cols+1)+j;
        triangles.push(v-cols-2, v-cols-1, v-1, v-1, v-cols-1, v);
      }
    }
  }
  if (xyz.length / 3 > 65535) throw new Error("Index overflow");
  const attributes = {POSITION: accessor(xyz, 3, {min,max}), NORMAL: accessor(normals, 3),
    TEXCOORD_0: accessor(uv, 2)};
  doc.meshes.push({name, primitives: [{attributes, indices: accessor(triangles, 1), material}]});
}
lathe("Body", 0, [
  [0,.018],[.24,.018],[.31,.018],[.327,.043],[.329,.092],[.35,.126],
  [.481,.212],[.594,.365],[.666,.60],[.69,.83],[.661,1.063],[.55,1.316],
  [.38,1.503],[.267,1.63],[.232,1.736],[.232,1.88],[.239,1.97],[.238,1.989],
]);
lathe("Neck interior", 1, [[.209,1.992],[.205,1.956],[.203,1.77],[.196,1.64],[.13,1.59],[0,1.59]]);
lathe("Lip", 2, [[.235,1.958],[.247,1.964],[.25,1.989],[.242,2],[.21,2],[.203,1.99],[.207,1.973]]);
doc.images.push({mimeType:"image/png", bufferView:view(glaze)});
doc.buffers.push({byteLength: length});
const json = Buffer.from(JSON.stringify(doc));
const jsonChunk = Buffer.concat([json, Buffer.alloc((4-json.length%4)%4, 0x20)]);
const u32 = (...values) => Buffer.from(new Uint32Array(values).buffer);
const header = u32(0x46546c67, 2, 28+jsonChunk.length+length, jsonChunk.length, 0x4e4f534a);
const glb = Buffer.concat([header, jsonChunk, u32(length,0x004e4942), ...pieces]);
await writeFile(new URL("vase.glb",root),glb);
console.log("vase.glb", glb.byteLength, "bytes");
