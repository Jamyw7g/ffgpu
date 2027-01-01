// Standalone WebGPU loader. Only load manifests and shaders from trusted origins.
export async function loadFFGPU(device, manifestURL, readText = fetchText) {
  const url = new URL(manifestURL, globalThis.location?.href);
  const spec = JSON.parse(await readText(url));
  if (spec.version !== 1 || spec.dtype !== "f32" || spec.layout !== "row-major") {
    throw new Error("Unsupported FFGPU manifest");
  }
  const usage = GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST;
  const slots = spec.slot_bytes.map(size => device.createBuffer({size, usage}));
  const staging = size => device.createBuffer({
    size, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
  });
  const output = staging(spec.output.bytes);
  let busy = false, disposed = false;
  const reports = [];
  let selected;

  function destroy() {
    if (busy) throw new Error("A dispatch is in progress");
    output.destroy();
    slots.forEach(buffer => buffer.destroy());
    disposed = true;
  }

  async function pipeline(stage, variant) {
    const shader = variant.shaders.find(s => s.target === "webgpu");
    if (!shader) throw new Error("Rebuild with --target webgpu");
    const code = await readText(new URL(shader.file, url));
    const module = device.createShaderModule({code});
    const pipeline = await device.createComputePipelineAsync({
      layout: "auto", compute: {module, entryPoint: shader.entry},
    });
    const bindGroup = device.createBindGroup({
      layout: pipeline.getBindGroupLayout(0),
      entries: stage.bindings.map(({binding, slot, bytes}) => ({
        binding, resource: {buffer: slots[slot], size: bytes},
      })),
    });
    return {pipeline, bindGroup, dispatch: variant.dispatch, name: variant.name};
  }

  // Keep the same storage slots for all alternatives. Only copy back when
  // checking a candidate or returning the final result.
  function encode(steps, repeats = 1, copy) {
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginComputePass();
    for (let i = 0; i < repeats; i++) {
      for (const {pipeline, bindGroup, dispatch} of steps) {
        pass.setPipeline(pipeline);
        pass.setBindGroup(0, bindGroup);
        pass.dispatchWorkgroups(...dispatch);
      }
    }
    pass.end();
    if (copy) encoder.copyBufferToBuffer(slots[copy.slot], 0, copy.buffer, 0, copy.bytes);
    return encoder.finish();
  }
  async function read(steps, binding, buffer) {
    device.queue.submit([encode(steps, 1, {...binding, buffer})]);
    await buffer.mapAsync(GPUMapMode.READ);
    try {
      return new Float32Array(buffer.getMappedRange()).slice();
    } finally {
      buffer.unmap();
    }
  }
  async function timed(steps, batch) {
    const cmd = encode(steps, batch);
    const start = performance.now();
    device.queue.submit([cmd]);
    await device.queue.onSubmittedWorkDone();
    return (performance.now() - start) * 1000 / batch;
  }

  async function tune(stage, primary) {
    const binding = stage.bindings.at(-1);
    const buffer = staging(binding.bytes);
    const accepted = [], rejected = [];
    let reference;
    const choices = [stage, ...stage.alternatives];
    choices.sort((a, b) => Number(b.name === stage.baseline) - Number(a.name === stage.baseline));
    try {
      for (const choice of choices) {
        try {
          const step = choice === stage ? primary : await pipeline(stage, choice);
          const values = await read([step], binding, buffer);
          reference ??= values;
          for (let i = 0; i < values.length; i++) {
            const expected = reference[i];
            if (!Number.isFinite(values[i]) || !Number.isFinite(expected) ||
                Math.abs(values[i] - expected) > 0.0002 + 0.0003 * Math.abs(expected)) {
              throw new Error("Numerical mismatch at element " + i);
            }
          }
          accepted.push({step, samples: []});
        } catch (error) {
          rejected.push({name: choice.name, reason: String(error)});
        }
      }
    } finally {
      buffer.destroy();
    }
    if (!accepted.length) throw new Error("No valid WebGPU candidate: " + JSON.stringify(rejected));
    const warm = await timed([accepted[0].step], 1);
    const batch = Math.min(32, Math.max(1, Math.ceil(1500 / Math.max(warm, 1))));
    for (let round = 0; round < 7; round++) {
      for (let i = 0; i < accepted.length; i++) {
        const trial = accepted[(i + round) % accepted.length];
        trial.samples.push(await timed([trial.step], batch));
      }
    }
    const trials = accepted.map(({step, samples}) => ({
      name: step.name, medianUs: samples.sort((a, b) => a - b)[3],
    }));
    const best = trials.reduce((a, b) => a.medianUs <= b.medianUs ? a : b);
    reports.push({selected: best.name, source: "wall_sync", batch, trials, rejected});
    return accepted.find(item => item.step.name === best.name).step;
  }

  try {
    const defaults = await Promise.all(spec.stages.map(stage => pipeline(stage, stage)));
    const names = new Set(spec.inputs.map(input => input.name).filter(name => name !== undefined));
    const search = spec.stages.some(stage => stage.alternatives?.length);
    for (const {values, slot} of spec.inputs) {
      if (values) device.queue.writeBuffer(slots[slot], 0, Float32Array.from(values));
    }
    async function run(inputs = {}) {
      if (disposed || busy) throw new Error("Session is disposed or already running");
      busy = true;
      try {
        for (const key of Object.keys(inputs)) {
          if (!names.has(key)) throw new Error("Unused tensor input " + key);
        }
        for (const {name, slot} of spec.inputs) {
          if (name === undefined) continue;
          const x = inputs[name];
          if (!(x instanceof Float32Array) || x.byteLength !== spec.slot_bytes[slot]) {
            throw new Error(`Expected ${spec.slot_bytes[slot] / 4} Float32 values for ${name}`);
          }
          device.queue.writeBuffer(slots[slot], 0, x);
        }
        if (!selected) {
          reports.length = 0;
          const steps = [];
          for (const [i, stage] of spec.stages.entries()) {
            let step = defaults[i];
            if (stage.alternatives?.length) step = await tune(stage, step);
            else reports.push({selected: step.name, source: "static"});
            steps.push(step);
            // Provide the selected stage output to the next candidate search.
            if (search && i + 1 < defaults.length) device.queue.submit([encode([step])]);
          }
          selected = steps;
        }
        return await read(selected, spec.output, output);
      } finally {
        busy = false;
      }
    }
    return {run, destroy, shape: spec.output.shape, reports};
  } catch (error) {
    destroy();
    throw error;
  }
}

async function fetchText(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return response.text();
}
