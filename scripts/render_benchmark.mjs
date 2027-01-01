// Usage: node scripts/render_benchmark.mjs metal > out/render-benchmark.json
import {execFileSync} from "node:child_process";
import {fileURLToPath} from "node:url";
process.chdir(fileURLToPath(new URL("../", import.meta.url)));
const device = process.argv[2] || "gpu";
const examples = {
  sunset: ["examples/sunset.ff","--size","1920x1080"],
  lens: ["examples/lens.ff","-i","out/sunset.png"],
  poster: ["examples/poster.ff","-i","out/sunset.png"],
  blur: ["--expr","blur(image)","-i","out/sunset.png"],
  ink: ["examples/ink.ff","-i","out/sunset.png"],
  layers: ["examples/layers.ff","-i","out/sunset.png","-i","out/poster.png","--size","960x540"],
};
const results = {};
for (const [name,program] of Object.entries(examples)) {
  const args = ["render",...program,"-o","out/" + name + ".png",
    "--device",device,"--verify","--bench","21","--no-cache","--json"];
  const log = execFileSync(process.env.FFGPU_BIN || "target/release/ffgpu", args,
    {encoding:"utf8", stdio:["ignore","pipe","inherit"]});
  const result = JSON.parse(log);
  if (result.verified_max_channel_error == null || result.verified_max_channel_error > 2)
    throw new Error("Missing pixel verification");
  results[name] = {args,...result};
}
console.log(JSON.stringify(results,null,2));
