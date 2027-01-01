// Run external validators on every exported stage. Also make a Vulkan test copy
// from HLSL to check DXC's interpretation separately from the Naga SPIR-V path.
import {execFileSync} from "node:child_process";
import {readFileSync} from "node:fs";
import {join} from "node:path";
import {strict as assert} from "node:assert";
const dxc=process.env.FFGPU_DXC || "dxc";
const run=(bin,...args)=>execFileSync(bin,args,{maxBuffer:8<<20,encoding:"utf8"});
const validate=file=>run("spirv-val","--target-env","vulkan1.0",file);
const target=(stage,name)=>stage.shaders.find(s=>s.target===name);
const inputs=process.argv.slice(2);
assert(inputs.length>0,"Provide scene fixture directories");
let pairs=0;
for (const dir of inputs) {
  const spec=JSON.parse(readFileSync(join(dir,"manifest.json"),"utf8"));
  assert.equal(spec.kind,"scene");
  const file=name=>join(dir,name);
  for (const p of [...spec.programs,spec.resolve].filter(Boolean)) for (const variant of [p,p.generic].filter(Boolean)) {
    const {stages}=variant;
    assert.deepEqual(stages.map(s=>s.kind),["vertex","fragment"]);
    run("glslang","-l",...stages.map(s=>file(target(s,"opengl").file)));
    for (const stage of stages) {
      validate(file(target(stage,"vulkan").file));
      const h=target(stage,"d3d");
      assert(h.binary,"Re-export with FFGPU_DXC=dxc to include DXIL");
      const info=run(dxc,"-dumpbin",file(h.binary));
      assert(info.includes("SV_Position") && info.includes("shader hash"),h.binary);
      const out=file(h.file+".spv");
      run(dxc,"-spirv","-fspv-target-env=vulkan1.0","-fvk-use-dx-layout",
        ...(stage.kind==="vertex"?["-fvk-invert-y"]:[]),
        "-HV",h.hlsl_version,"-E",h.entry,"-T",h.profile,"-O3","-Fo",out,file(h.file));
      validate(out);
    }
    pairs++;
  }
}
console.log(pairs,"GLSL pairs,",2*pairs,"DXIL containers and",4*pairs,"SPIR-V modules (Naga + DXC) validated");
