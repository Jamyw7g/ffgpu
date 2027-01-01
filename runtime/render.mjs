// Negotiate useful limits without allocating textures or changing compute limits.
export async function requestGraphicsDevice(adapter) {
  if (!adapter) throw new Error("No WebGPU adapter available");
  return adapter.requestDevice({requiredLimits:{
    maxTextureDimension2D:Math.min(16384,adapter.limits.maxTextureDimension2D),
    maxBufferSize:Math.min(1073741824,adapter.limits.maxBufferSize),
  }});
}

// Load a trusted "ffgpu compile -t webgpu" package.
// draw() leaves the image on the GPU. run() also returns packed, top-down RGBA8.
export async function loadPicture(device, manifestURL, readText = fetchText) {
  const url = new URL(manifestURL, globalThis.location?.href);
  const spec = JSON.parse(await readText(url));
  if (spec.kind !== "render" || spec.version !== 1 || spec.output.format !== "rgba8unorm") {
    throw new Error("Expected an FFGPU render package");
  }
  const {width, height, format} = spec.output;
  const size = [width, height];
  const limit = Math.min(16384, device.limits.maxTextureDimension2D);
  const valid = n => Number.isInteger(n) && n > 0 && n <= limit;
  if (!size.every(valid)) throw new Error("Image dimensions must be in 1.." + limit);
  const inputs = spec.inputs.map(input => input.name);
  const row = width * 4;
  const pitch = Math.ceil(row / 256) * 256;

  async function stage(kind) {
    const s = spec.stages.find(s => s.kind === kind)?.shaders.find(s => s.target === "webgpu");
    if (!s) throw new Error("Missing " + kind + " shader, build with -t webgpu");
    const code = await readText(new URL(s.file, url));
    return {module: device.createShaderModule({code}), entryPoint: s.entry};
  }
  const [vertex, fragment] = await Promise.all([stage("vertex"), stage("fragment")]);
  const pipeline = await device.createRenderPipelineAsync({
    layout: "auto", vertex, fragment: {...fragment, targets: [{format}]},
    primitive: {topology: "triangle-list", cullMode: "none"},
  });
  const uploads = new Map();
  let bind, previous, target, staging, busy = false, disposed = false;

  // GPUTexture inputs are borrowed. Raw byte inputs use reusable private textures.
  function texture(name, value) {
    if (!value) throw new Error("Missing image " + name);
    const {width: w, height: h, data} = value;
    if (typeof value.createView === "function") {
      if (!valid(w) || !valid(h) || value.format !== format || value.sampleCount !== 1 ||
          value.depthOrArrayLayers !== 1 || value.dimension !== "2d" ||
          !(value.usage & GPUTextureUsage.TEXTURE_BINDING)) {
        throw new Error("Expected a sampled 2D RGBA8 texture for " + name);
      }
      return value;
    }
    if (![w, h].every(valid) ||
        !ArrayBuffer.isView(data) || data.BYTES_PER_ELEMENT !== 1 || data.byteLength !== 4 * w * h) {
      throw new Error("Expected {width, height, data} with RGBA8 pixels for " + name);
    }
    let tex = uploads.get(name);
    if (!tex || tex.width !== w || tex.height !== h) {
      tex?.destroy();
      tex = device.createTexture({size: [w, h], format,
        usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST});
      uploads.set(name, tex);
    }
    device.queue.writeTexture({texture: tex}, data, {bytesPerRow: w * 4}, [w, h]);
    return tex;
  }

  function render(images, dest, copy) {
    if (disposed) throw new Error("Picture already destroyed");
    for (const name of Object.keys(images)) {
      if (!inputs.includes(name)) throw new Error("Unused image " + name);
    }
    if (!dest) {
      target ??= device.createTexture({size, format, usage:
        GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC | GPUTextureUsage.TEXTURE_BINDING});
      dest = target;
    }
    if (dest.width !== width || dest.height !== height || dest.format !== format ||
        dest.sampleCount !== 1 || dest.dimension !== "2d" || dest.depthOrArrayLayers !== 1 ||
        !(dest.usage & GPUTextureUsage.RENDER_ATTACHMENT)) {
      throw new Error("Expected an RGBA8 render target of size " + width + "x" + height);
    }
    const textures = inputs.map(name => texture(name, images[name]));
    if (textures.includes(dest)) throw new Error("An input cannot also be the render target");
    if (textures.length && (!previous || textures.some((t, i) => t !== previous[i]))) {
      bind = device.createBindGroup({
        layout: pipeline.getBindGroupLayout(0),
        entries: spec.inputs.map(({binding}, i) => ({binding, resource: textures[i].createView()})),
      });
      previous = textures;
    }
    const encoder = device.createCommandEncoder();
    const pass = encoder.beginRenderPass({colorAttachments: [{
      view: dest.createView(), loadOp: "clear", storeOp: "store", clearValue: [0, 0, 0, 0],
    }]});
    pass.setPipeline(pipeline);
    if (bind) pass.setBindGroup(0, bind);
    pass.draw(3);
    pass.end();
    if (copy) {
      staging ??= device.createBuffer({
        size: pitch * height, usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
      });
      encoder.copyTextureToBuffer({texture: dest}, {buffer: staging, bytesPerRow: pitch}, size);
    }
    device.queue.submit([encoder.finish()]);
    return dest;
  }

  function draw(images = {}, dest) {
    return render(images, dest, false);
  }

  async function run(images = {}) {
    if (busy) throw new Error("A readback is already in progress");
    if (pitch*height > device.limits.maxBufferSize) throw new Error("Image readback exceeds maxBufferSize. Request a larger buffer limit or use draw().");
    busy = true;
    try {
      render(images, undefined, true);
      await staging.mapAsync(GPUMapMode.READ);
      try {
        const mapped = new Uint8Array(staging.getMappedRange());
        const out = new Uint8Array(row * height);
        for (let i = 0; i < height; ++i) out.set(mapped.subarray(i * pitch, i * pitch + row), i * row);
        return out;
      } finally {
        staging.unmap();
      }
    } finally {
      busy = false;
    }
  }

  function destroy() {
    if (busy) throw new Error("A readback is in progress");
    if (disposed) return;
    disposed = true;
    for (const tex of uploads.values()) tex.destroy();
    uploads.clear();
    staging?.destroy();
    target?.destroy();
    bind = previous = undefined;
  }
  return {width, height, samplesPerPixel:spec.samples_per_pixel ?? 1, inputs, draw, run, destroy};
}

async function fetchText(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(url + ": HTTP " + response.status);
  return response.text();
}
