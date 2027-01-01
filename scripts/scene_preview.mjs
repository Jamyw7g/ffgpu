// Pack real .ff exports and CPU reference images into a single offline example.
import {execFileSync} from "node:child_process";
import {readFileSync, mkdirSync, writeFileSync} from "node:fs";
import {join, resolve} from "node:path";
import {fileURLToPath} from "node:url";
import {gzipSync} from "node:zlib";
process.chdir(fileURLToPath(new URL("../",import.meta.url)));
const compiler=resolve(process.env.FFGPU_BIN || "target/release/ffgpu");
const build=(...args)=>execFileSync(compiler,args,{stdio:"inherit"});
const text=path=>readFileSync(path,"utf8");
const width=1920, height=1152, aa="4";
const size=width+"x"+height;
const items=[];
const inkDir=join("target","scene-preview","ink");
build("compile","examples/ink.ff","--size",size,"-t","webgpu","-o",inkDir);
const inkManifest=text(join(inkDir,"manifest.json"));
const inkProgram={source:text("examples/ink.ff"),files:{"manifest.json":inkManifest}};
for (const stage of JSON.parse(inkManifest).stages) {
  const file=stage.shaders[0].file;
  inkProgram.files[file]=text(join(inkDir,file));
}
for (const [id,title,summary] of [
  ["studio","Still Life","GLB · Mixed materials and three lights"],
  ["wave","Tide","Displacement and interpolation"],
  ["tiles","Glazed Tiles","glTF · Five texture channels"],
  ["boat","Paper Boat","OBJ · Materials and mesh reuse"],
  ["paint","Light Trails","Custom projection and sampling"],
  ["transparency","Layers","Blending and depth testing"]
]) {
  const dir=join("target","scene-preview",id);
  const src=join("examples",id+".ff");
  build("compile",src,"--size",size,"--aa",aa,"-t","webgpu","-o",dir);
  const color=join(dir,"color.png"),depth=join(dir,"depth.png");
  build("run",src,"--size",size,"--aa",aa,"--device","cpu","--depth-out",depth,"-o",color);
  const ink=join(dir,"ink.png");
  build("run","examples/ink.ff","--device","cpu","-i",color,"-o",ink);
  const spec=JSON.parse(text(join(dir,"manifest.json")));
  const files=["manifest.json",...[...spec.programs,spec.resolve].filter(Boolean).flatMap(p=>p.stages.map(s=>s.shaders[0].file)),
    ...spec.meshes.flatMap(m=>[m.vertices,m.indices]),...spec.textures.map(t=>t.file),...spec.draws.map(d=>d.uniform)];
  const payload=Object.fromEntries(files.map(file=>[file,readFileSync(join(dir,file)).toString("base64")]));
  const archive=gzipSync(JSON.stringify(payload),{level:9}).toString("base64");
  const png=file=>"data:image/png;base64,"+readFileSync(file).toString("base64");
  items.push({id,title,summary,animated:spec.animated,archive,source:text(src),stats:spec.stats,color:png(color),depth:png(depth),ink:png(ink)});
}
const bundle=JSON.stringify({width,height,items,inkProgram}).replaceAll("<","\\u003c");
const html=text("examples/scene.html")
  .replace("/*VIEWER_LANGUAGE*/", () => text("examples/viewer.mjs"))
  .replace('/*VIEWER_LABELS*/""', () => JSON.stringify(text("examples/viewer.zh.txt")).replaceAll("<","\\u003c"))
  .replace("/*SCENE_RUNTIME*/",()=>text("runtime/scene.mjs"))
  .replace("/*RENDER_RUNTIME*/",()=>text("runtime/render.mjs"))
  .replace("/*SCENE_DATA*/null",()=>bundle);
mkdirSync("out",{recursive:true});
writeFileSync("out/ffgpu-scene.html",html);
console.log("out/ffgpu-scene.html");
