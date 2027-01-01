// Compile a self-contained WebGPU example. No server or third-party JavaScript required.
import {execFileSync} from "node:child_process";
import {mkdirSync, readFileSync, writeFileSync} from "node:fs";
import {join, resolve} from "node:path";
import {fileURLToPath} from "node:url";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));
const compiler = resolve(process.env.FFGPU_BIN || "target/release/ffgpu");
const build = (...args) => execFileSync(compiler, args, {stdio: "inherit"});
const text = path => readFileSync(path, "utf8");
const root = join("target", "preview");
const width = 1920, height = 1080;
const size = width + "x" + height;
const items = [];
for (const [id, title, summary] of [
  ["sunset", "Lake at Sunset", "Procedural drawing"],
  ["lens", "Glass Sphere", "Sampling and refraction"],
  ["poster", "Duotone", "Luminance mapping"],
  ["mono", "Monochrome", "Grayscale"],
  ["ink", "Ink", "Edge detection"],
  ["portrait", "Circle Crop", "Alpha mask"],
]) {
  const path = join(root, id);
  const source = join("examples", id + ".ff");
  const aa = ["sunset","lens","portrait"].includes(id) ? "4" : "1";
  build("compile", source, "--size", size, "--aa", aa, "-t", "webgpu", "-o", path);
  const files = {"manifest.json": text(join(path, "manifest.json"))};
  for (const stage of JSON.parse(files["manifest.json"]).stages) {
    const file = stage.shaders[0].file;
    files[file] = text(join(path, file));
  }
  // Real FFGPU references make the demo usable in a browser without WebGPU.
  const png = join(path, "reference.png");
  const input = id === "sunset" ? [] : ["-i", join(root,"sunset","reference.png")];
  build("run", source, "--device", "cpu", "--size", size, "--aa", aa, ...input, "-o", png);
  items.push({id, title, summary, source: text(source), files,
    png: "data:image/png;base64," + readFileSync(png).toString("base64")});
}
const bundle = JSON.stringify({width,height,items}).replaceAll("<","\\u003c");
const html = text("examples/preview.html")
  .replace("/*VIEWER_LANGUAGE*/", () => text("examples/viewer.mjs"))
  .replace('/*VIEWER_LABELS*/""', () => JSON.stringify(text("examples/viewer.zh.txt")).replaceAll("<","\\u003c"))
  .replace("/*FFGPU_RUNTIME*/", () => text("runtime/render.mjs"))
  .replace("/*FFGPU_BUNDLE*/null", () => bundle);
mkdirSync("out",{recursive:true});
writeFileSync("out/ffgpu-render.html",html);
console.log("out/ffgpu-render.html");
