// Validate the standalone D3D12 sample's input against the canonical package.
import {readFileSync} from "node:fs";
import {join} from "node:path";
import {strict as assert} from "node:assert";

const dirs=process.argv.slice(2);
assert(dirs.length,"Pass one or more packages exported using --dxc dxc");
const summary={compute:0,render:0,scene:0};
for (const dir of dirs) {
  const read=file=>readFileSync(join(dir,file));
  const m=JSON.parse(read("manifest.json"));
  const actual=read("program.dx12").toString().trim().split(/\s+/);
  const expected=["FFGPU1",m.kind];
  function binary(stage) {
    const file=stage.shaders.find(s=>s.target==="d3d").binary;
    assert.equal(read(file).subarray(0,4).toString("ascii"),"DXBC");
    return file;
  }
  if (m.kind==="compute") {
    expected.push(m.slot_bytes.length,m.inputs.length,m.stages.length,m.output.slot,
                  m.output.bytes,m.output.shape.length,...m.output.shape,...m.slot_bytes);
    const ready=new Set();
    for (const input of m.inputs) {
      expected.push(input.slot,input.name??"-");
      ready.add(input.slot);
      if (input.values) {
        const values=new Float32Array(input.values);
        assert.equal(values.byteLength,m.slot_bytes[input.slot]);
        expected.push(values.length);
        for (const bits of new Uint32Array(values.buffer)) expected.push(bits);
      }
    }
    for (const stage of m.stages) {
      expected.push(binary(stage),...stage.dispatch,stage.bindings.length);
      assert(stage.bindings.length>0 && stage.bindings.length<=8);
      for (const [i,b] of stage.bindings.entries()) {
        assert.equal(b.binding,i);
        assert(b.bytes<=m.slot_bytes[b.slot]);
        const write=b.access==="read_write";
        assert.equal(write,i+1===stage.bindings.length);
        if (write) ready.add(b.slot);
        else assert(ready.has(b.slot));
        expected.push(b.slot,b.binding,Number(write));
      }
    }
    assert(ready.has(m.output.slot));
  } else if (m.kind==="render") {
    expected.push(m.output.width,m.output.height,m.inputs.length,...m.stages.map(binary),
                  ...m.inputs.map(s=>s.binding));
  } else {
    assert.equal(m.kind,"scene");
    assert(read("scene.dx12").length && read("generic.dx12").length);
  }
  assert.deepEqual(actual,expected.map(String),dir);
  summary[m.kind]++;
}
console.log("Validated DXIL program indices",summary);
