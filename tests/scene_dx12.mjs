// Check the compiler-generated D3D12 indices against the authoritative manifest.
import {readFileSync} from "node:fs";
import {join} from "node:path";
import {strict as assert} from "node:assert";
assert(process.argv.length>2,"Provide fixture directories");
for (const dir of process.argv.slice(2)) {
  const m=JSON.parse(readFileSync(join(dir,"manifest.json"),"utf8"));
  assert.equal(m.kind,"scene");
  assert.equal(m.geometry.stride,64);
  const image=m.output;
  if (m.resolve) {
    const names=m.resolve.stages.map(s=>s.shaders.find(t=>t.target==="d3d").binary);
    assert.deepEqual(names,["resolve.vert.dxil","resolve.frag.dxil"]);
    for (const name of names) assert.equal(readFileSync(join(dir,name)).subarray(0,4).toString("ascii"),"DXBC");
  }
  for (const generic of [false,true]) {
    const header=[image.width,image.height,...image.clear,Number(m.depth.compare==="less"),m.textures.length,m.draws.length];
    if (m.samples_per_pixel>1) header.push(m.samples_per_pixel);
    const lines=[header];
    for (const t of m.textures) lines.push([t.width,t.height,t.file]);
    for (const d of m.draws) {
      const mesh=m.meshes[d.mesh], pair=m.programs[d.program];
      const shaders=(generic && pair.generic ? pair.generic : pair).stages;
      const binaries=shaders.map(s=>s.shaders.find(t=>t.target==="d3d")?.binary);
      assert(binaries.every(Boolean),"DXIL files require FFGPU_DXC=dxc");
      const refs=Array(5).fill(-1);
      for (const t of d.textures) refs[t.binding-1]=t.texture;
      lines.push([...binaries,mesh.vertices,mesh.indices,mesh.index_count,d.uniform,Number(d.blend),Number(d.depth_write),...refs]);
    }
    for (const line of lines) for (const file of line.filter(t=>typeof t==="string")) {
      assert(/^[a-zA-Z0-9_.-]+$/.test(file));
      const bytes=readFileSync(join(dir,file));
      if (file.endsWith(".dxil")) assert.equal(bytes.subarray(0,4).toString("ascii"),"DXBC");
    }
    const index=readFileSync(join(dir,generic?"generic.dx12":"scene.dx12"),"utf8").trim().split(/\r?\n/);
    assert.equal(index.length,lines.length);
    for (const [i,row] of lines.entries()) {
      const fields=index[i].split(" ");
      assert.deepEqual(fields.map((x,j)=>typeof row[j]==="number"?Number(x):x),row);
    }
  }
}
