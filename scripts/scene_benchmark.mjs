// Run from the project root. Each requested API must work without CPU fallback.
import {execFileSync} from "node:child_process";
import {readFileSync, mkdirSync, writeFileSync} from "node:fs";
import {strict as assert} from "node:assert";
import {join} from "node:path";
const binary=process.env.FFGPU_BIN || (process.platform==="win32" ? "target/release/ffgpu.exe" : "target/release/ffgpu");
const dest="out/3d";
const size="1280x768", samples=21;
const devices=process.argv.length>2 ? process.argv.slice(2) : ["gpu"];
const results=[];
mkdirSync(dest,{recursive:true});
for (const device of devices) {
  assert(["metal","vulkan","opengl","d3d","gpu"].includes(device),"Expected a native GPU backend");
  for (const name of ["ball","tiles","paint","studio"]) {
    const base=join(dest,name+"-"+device+"-hd");
    const source="examples/"+name+".ff";
    const stats=execFileSync(binary,["run",source,"--device",device,"--verify","--bench",String(samples),
        "--size",size,"--aa","1","--no-cache","-o",base+".png","--json"],{encoding:"utf8",stdio:["ignore","pipe","inherit"]});
    const r=JSON.parse(stats);
    const {trials,selected,rejected}=r.report;
    assert.equal(r.report.source,"measured_cpu_checked");
    assert.equal(trials.length,2);
    assert.deepEqual(rejected,[]);
    assert.equal(trials.find(t=>t.name===selected).timing.median_us,Math.min(...trials.map(t=>t.timing.median_us)));
    assert.equal(r.verification.pixels,1280*768);
    assert.equal(r.benchmark.samples,samples);
    writeFileSync(base+".json",stats);
    results.push({source,...r});
  }
}
const version=JSON.parse(readFileSync("Cargo.lock","utf8").match(/name = "ffgpu"\s+version = ("[^"]+")/)[1]);
const output=join("out","scene-benchmark.json");
writeFileSync(output,JSON.stringify({version,size,samples,results},null,2)+"\n");
console.table(results.map(r=>({api:r.backend,source:r.source,timer:r.timer,
  ...Object.fromEntries(r.report.trials.map(t=>[t.name,Number(t.timing.median_us.toFixed(2))])),
  selected:r.report.selected,repeat_us:r.benchmark.median_us})));
console.log(output);
