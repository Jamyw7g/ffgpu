// Headless counterpart to webgpu.html. Requires Node 22+ and the Dawn webgpu module.
// Usage: node examples/native/webgpu.mjs out/studio-shaders -o out/webgpu.png
import {readFile, writeFile, mkdir} from "node:fs/promises";
import {dirname, join, isAbsolute} from "node:path";
import {pathToFileURL} from "node:url";
import {crc32, deflateSync} from "node:zlib";
import {requestGraphicsDevice} from "../../runtime/render.mjs";
import {loadScene} from "../../runtime/scene.mjs";

function png({width, height, color}) {
  function chunk(type, data) {
    const tag = Buffer.from(type);
    const size = Buffer.alloc(4), checksum = Buffer.alloc(4);
    size.writeUInt32BE(data.length);
    checksum.writeUInt32BE(crc32(data, crc32(tag)));
    return Buffer.concat([size,tag,data,checksum]);
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width);
  header.writeUInt32BE(height,4);
  header.set([8,6],8); // RGBA8
  const stride = 4*width;
  const rows = Buffer.alloc((stride+1)*height); // zero filter byte before every row
  for (let y=0;y<height;y++) rows.set(color.subarray(y*stride,(y+1)*stride),y*(stride+1)+1);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a","hex"),
    chunk("IHDR",header),chunk("IDAT",deflateSync(rows)),chunk("IEND",Buffer.alloc(0))]);
}

async function save(file,data) {
  await mkdir(dirname(file),{recursive:true});
  await writeFile(file,data);
}

async function main([dir,...args]) {
  let output, depth, time, tune="auto";
  while (args.length) {
    const opt=args.shift();
    if (opt==="--generic") {tune="baseline"; continue;}
    if (opt==="--static") {tune="off"; continue;}
    if (!args.length) throw Error("Missing value for "+opt);
    if (opt==="-o") output=args.shift();
    else if (opt==="--depth-raw") depth=args.shift();
    else if (opt==="--time") time=Number(args.shift());
    else throw Error("Unknown option "+opt);
  }
  if (!dir || !output?.toLowerCase().endsWith(".png") || dir==="--help") {
    console.log("Usage: node examples/native/webgpu.mjs <package-dir> -o image.png [--depth-raw depth.f32] [--time SECONDS] [--generic|--static]");
    if (dir!=="--help") process.exitCode=2;
    return;
  }
  if (depth && pathToFileURL(output).href===pathToFileURL(depth).href)
    throw Error("Choose separate paths for color and depth");
  const module=process.env.FFGPU_DAWN || "webgpu";
  const {globals,create}=await import(isAbsolute(module) ? pathToFileURL(module).href : module);
  Object.assign(globalThis,globals);
  const gpu=create([]);
  const adapter=await gpu.requestAdapter();
  if (!adapter) throw Error("No WebGPU adapter available");
  const device=await requestGraphicsDevice(adapter);
  const errors=[];
  device.addEventListener("uncapturederror",e=>errors.push(e.error.message));
  let scene;
  try {
    const url=pathToFileURL(join(dir,"manifest.json"));
    scene=await loadScene(device,url,u=>readFile(u),{tune});
    if (time!==undefined) scene.setTime(time);
    const frame=await scene.run();
    if (errors.length) throw Error(errors.join("\n"));
    await save(output,png(frame));
    if (depth) await save(depth,new Uint8Array(frame.depth.buffer,frame.depth.byteOffset,frame.depth.byteLength));
    console.log("WebGPU",scene.report.selected,frame.width+"x"+frame.height,output);
  } finally {
    scene?.destroy();
    device.destroy();
  }
}

main(process.argv.slice(2)).catch(e=>{console.error(e.message);process.exitCode=1;});
