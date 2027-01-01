// Load a trusted "ffgpu compile -t webgpu" package. No framework required.
// readBytes(URL) may return a Uint8Array or an ArrayBuffer (browser, Node, or in-memory).
export async function loadScene(device, manifestURL, readBytes = fetchBytes, options = {}) {
  const url = new URL(manifestURL, globalThis.location?.href);
  const bytes = async (file, length) => {
    const data = await readBytes(new URL(file, url));
    const view = ArrayBuffer.isView(data)
      ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data);
    if (length !== undefined && length !== view.byteLength) throw new Error("Wrong size for " + file);
    return view;
  };
  const text = async file => new TextDecoder().decode(await bytes(file));
  const spec = JSON.parse(await text(url));
  if (spec.kind !== "scene" || spec.version !== 1 || spec.output.format !== "rgba8unorm" ||
      spec.depth.format !== "depth32float" || spec.geometry.stride !== 64 || spec.uniform.bytes !== 560) {
    throw new Error("Expected an FFGPU scene v1 package");
  }
  const {width, height, format} = spec.output;
  const size = [width, height];
  const samplesPerPixel = spec.samples_per_pixel ?? 1;
  const grid = spec.resolve?.grid ?? 1;
  const raster = [width*grid, height*grid];
  const limit = Math.min(16384,device.limits.maxTextureDimension2D);
  const valid = n => Number.isInteger(n) && n > 0 && n <= limit;
  if (![1,2,4].includes(grid) || grid*grid !== samplesPerPixel ||
      (spec.resolve && (raster[0]!==spec.resolve.width || raster[1]!==spec.resolve.height))) {
    throw new Error("Invalid scene supersampling settings");
  }
  if (!size.every(valid) || !raster.every(valid) || spec.textures.some(t=>![t.width,t.height].every(valid))) {
    throw new Error("Scene, supersampled raster and texture dimensions must be in 1.." + limit);
  }
  const objects = [];
  let closed = false, busy = false;
  const alive = () => { if (closed) throw new Error("Scene already destroyed"); };
  const own = obj => { objects.push(obj); return obj; };
  function destroy() {
    if (busy) throw new Error("Wait for readback before destroying a scene");
    if (closed) return;
    closed = true;
    for (const obj of objects) obj.destroy();
  }

  try {
    const buffer = (data, usage) => {
      const b = own(device.createBuffer({size:data.byteLength, usage, mappedAtCreation:true}));
      new Uint8Array(b.getMappedRange()).set(data);
      b.unmap();
      return b;
    };
    const meshes = [];
    for (const m of spec.meshes) {
      const vertices = buffer(await bytes(m.vertices, m.vertex_count * spec.geometry.stride), GPUBufferUsage.VERTEX);
      const indices = buffer(await bytes(m.indices, m.index_count * 4), GPUBufferUsage.INDEX);
      meshes.push({vertices, indices, count:m.index_count});
    }
    const textures = [];
    for (const t of spec.textures) {
      const dims = [t.width, t.height];
      const data = await bytes(t.file, t.width * t.height * 4);
      const tex = own(device.createTexture({size:dims,format:t.format,
        usage:GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST}));
      device.queue.writeTexture({texture:tex},data,{bytesPerRow:t.width*4},dims);
      textures.push(tex.createView());
    }
    const tune = options.tune ?? "auto", samples = options.samples ?? 7;
    if (!["auto","off","baseline","refresh"].includes(tune) ||
        !Number.isInteger(samples) || samples<1 || samples>101) throw new Error("Invalid scene tuning options");
    const variants = spec.programs.some(p=>p.generic);
    const measure = variants && (tune==="refresh" || (tune==="auto" && raster[0]*raster[1]<=8388608));
    const candidates = measure ? ["generic","specialized"]
      : [variants && tune==="baseline" ? "generic" : "specialized"];
    const programs = new Map(), pipelines = new Map(), draws = [];
    let selected = candidates[0];
    const report = {source:"static",selected,trials:[],rejected:[]};
    async function stages(code) {
      const stage = async kind => {
        const info = code.stages.find(s=>s.kind===kind)?.shaders.find(s=>s.target==="webgpu");
        if (!info) throw new Error("Missing WebGPU " + kind + " shader");
        return {module:device.createShaderModule({code:await text(info.file)}),entryPoint:info.entry};
      };
      return {vertex:await stage("vertex"),fragment:await stage("fragment")};
    }
    async function getPipeline(d,name) {
      const p = spec.programs[d.program];
      const code = name==="generic" && p.generic ? p.generic : p;
      if (!programs.has(code)) programs.set(code,await stages(code));
      const key = [d.program,code===p,d.depth_write,d.blend].join("/");
      if (!pipelines.has(key)) {
        const {vertex,fragment} = programs.get(code);
        const {stride, attributes, topology, cull_mode} = spec.geometry;
        const pipeline = await device.createRenderPipelineAsync({
          layout:"auto",
          vertex:{...vertex,buffers:[{arrayStride:stride,attributes}]},
          fragment:{...fragment,targets:[{format,blend:d.blend ? spec.blend : undefined}]},
          primitive:{topology,cullMode:cull_mode},
          depthStencil:{format:spec.depth.format,depthCompare:spec.depth.compare,depthWriteEnabled:d.depth_write},
        });
        pipelines.set(key,pipeline);
      }
      return pipelines.get(key);
    }
    for (const d of spec.draws) {
      const data = await bytes(d.uniform,spec.uniform.bytes);
      const uniform = buffer(data,GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST);
      const entries = [
        {binding:0,resource:{buffer:uniform}},
        ...d.textures.map(({binding,texture}) => ({binding,resource:textures[texture]})),
      ];
      const plans = {};
      for (const name of candidates) {
        const pipeline = await getPipeline(d,name);
        const group = device.createBindGroup({layout:pipeline.getBindGroupLayout(0),entries});
        plans[name] = {pipeline,group};
      }
      draws.push({plans,uniform,mesh:meshes[d.mesh],center:d.world_center,blend:d.blend});
    }
    const usage = GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC | GPUTextureUsage.TEXTURE_BINDING;
    const color = own(device.createTexture({size,format,usage}));
    const depth = own(device.createTexture({size,format:spec.depth.format,usage}));
    const depthView = depth.createView();
    // Reuse supersampled attachments for every draw, including live camera changes.
    let resolve;
    if (grid>1) {
      const scratch = format => own(device.createTexture({size:raster,format,
        usage:GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING})).createView();
      const highColor=scratch(format), highDepth=scratch(spec.depth.format);
      const {vertex,fragment}=await stages(spec.resolve);
      const pipeline=await device.createRenderPipelineAsync({
        layout:"auto",vertex,fragment:{...fragment,targets:[{format}]},
        depthStencil:{format:spec.depth.format,depthCompare:"always",depthWriteEnabled:true}
      });
      const group=device.createBindGroup({layout:pipeline.getBindGroupLayout(0), entries:[
        {binding:spec.resolve.color_binding,resource:highColor},
        {binding:spec.resolve.depth_binding,resource:highDepth}
      ]});
      resolve={pipeline,group,highColor,highDepth};
    }
    let useAA = !!resolve;
    function setAntialias(enabled) {
      alive();
      if (enabled && !resolve) throw new Error("Rebuild the scene with --aa 4 or --aa 16 first");
      useAA=!!enabled;
    }
    const offsets = spec.uniform.offsets;
    const pitch = Math.ceil(width*4/256)*256;
    let colorBuf, depthBuf;

    function setTime(seconds) {
      alive();
      const t = new Float32Array([seconds]);
      if (!Number.isFinite(seconds) || !Number.isFinite(t[0])) throw new Error("Invalid time");
      for (const d of draws) device.queue.writeBuffer(d.uniform,offsets.time,t);
    }

    function setCamera(eye, target = spec.camera.target) {
      alive();
      const {vp,back} = cameraMatrix(eye,target,spec.camera,width/height);
      const view = new Float32Array([...vp,...eye]);
      const camera = new Float32Array([...back,Number(spec.camera.ortho>0)]);
      if (!view.every(Number.isFinite)) throw new Error("Invalid camera");
      for (const d of draws) {
        device.queue.writeBuffer(d.uniform,offsets.view_projection,view);
        device.queue.writeBuffer(d.uniform,offsets.camera,camera);
      }
      draws.sort((a,b) => a.blend && b.blend
        ? dot(a.center,back) - dot(b.center,back) : Number(a.blend)-Number(b.blend));
    }

    // Record a pass for composition with another render or compute stage.
    function encode(encoder,dest=color) {
      alive();
      if (dest.width!==width || dest.height!==height || dest.format!==format || dest.sampleCount!==1 ||
          dest.depthOrArrayLayers!==1 || dest.dimension!=="2d" || !(dest.usage&GPUTextureUsage.RENDER_ATTACHMENT)) {
        throw new Error("Expected an RGBA8 render target at " + width + "x" + height);
      }
      const view=dest.createView();
      const begin=(target,z)=>encoder.beginRenderPass({
        colorAttachments:[{view:target,loadOp:"clear",storeOp:"store",clearValue:spec.output.clear}],
        depthStencilAttachment:{view:z,depthLoadOp:"clear",depthStoreOp:"store",depthClearValue:spec.depth.clear}
      });
      const pass = useAA ? begin(resolve.highColor,resolve.highDepth) : begin(view,depthView);
      for (const {plans,mesh} of draws) {
        const {pipeline,group} = plans[selected];
        pass.setPipeline(pipeline);
        pass.setBindGroup(0,group);
        pass.setVertexBuffer(0,mesh.vertices);
        pass.setIndexBuffer(mesh.indices,spec.geometry.index_format);
        pass.drawIndexed(mesh.count);
      }
      pass.end();
      if (useAA) {
        const final=begin(view,depthView);
        final.setPipeline(resolve.pipeline);
        final.setBindGroup(0,resolve.group);
        final.draw(3);
        final.end();
      }
      return dest;
    }
    function draw(dest=color) {
      const encoder = device.createCommandEncoder();
      encode(encoder,dest);
      device.queue.submit([encoder.finish()]);
      return dest;
    }
    async function run() {
      alive();
      if (busy) throw new Error("A scene readback is already pending");
      if (pitch*height>device.limits.maxBufferSize) throw new Error("Scene readback exceeds maxBufferSize. Request a larger buffer limit or use draw().");
      busy = true;
      const staging = () => own(device.createBuffer({size:pitch*height,
        usage:GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ}));
      const read = async (buf,Type) => {
        await buf.mapAsync(GPUMapMode.READ);
        try {
          const padded = new Uint8Array(buf.getMappedRange());
          const tight = new Uint8Array(width*height*4);
          for (let y=0;y<height;y++) tight.set(padded.subarray(y*pitch,y*pitch+width*4),y*width*4);
          return new Type(tight.buffer);
        } finally { buf.unmap(); }
      };
      try {
        colorBuf ??= staging();
        depthBuf ??= staging();
        const encoder = device.createCommandEncoder();
        encode(encoder);
        encoder.copyTextureToBuffer({texture:color},{buffer:colorBuf,bytesPerRow:pitch},size);
        encoder.copyTextureToBuffer({texture:depth,aspect:"depth-only"},{buffer:depthBuf,bytesPerRow:pitch},size);
        device.queue.submit([encoder.finish()]);
        const maps = await Promise.allSettled([read(colorBuf,Uint8Array),read(depthBuf,Float32Array)]);
        for (const m of maps) if (m.status === "rejected") throw m.reason;
        return {color:maps[0].value,depth:maps[1].value,width,height};
      } finally { busy=false; }
    }
    if (measure) {
      // Both candidates share the uploaded meshes, textures, uniforms and frame targets.
      selected="generic";
      const reference=await run();
      selected="specialized";
      const trial=await run();
      const different=trial.color.some((v,i)=>Math.abs(v-reference.color[i])>3)
        || trial.depth.some((v,i)=>!Number.isFinite(v) || Math.abs(v-reference.depth[i])>2e-5);
      if (different) {
        selected="generic";
        report.rejected.push("specialized: frame mismatch");
      } else {
        const times={generic:[],specialized:[]};
        for (let round=0;round<samples+3;round++) {
          for (let i=0;i<2;i++) {
            selected=candidates[(round+i)%2];
            const start=performance.now();
            draw();
            await device.queue.onSubmittedWorkDone();
            if (round>=3) times[selected].push((performance.now()-start)*1000);
          }
        }
        report.trials=candidates.map(name=>{
          const t=times[name].sort((a,b)=>a-b);
          return {name,median_us:(t[Math.floor(samples/2)]+t[Math.floor((samples-1)/2)])/2,samples};
        });
        report.source="measured_gpu_checked";
        report.timer="wall_sync";
        selected=report.trials[1].median_us<report.trials[0].median_us?"specialized":"generic";
      }
      report.selected=selected;
      for (const d of draws) for (const name of candidates) if (name!==selected) delete d.plans[name];
    }
    programs.clear();
    pipelines.clear();
    return {width,height,color,depth,report,samplesPerPixel,camera:structuredClone(spec.camera),stats:spec.stats,
      animated:spec.animated ?? true,initialTime:spec.time ?? 0,
      draw,encode,run,setTime,setCamera,setAntialias,destroy};
  } catch (error) { destroy(); throw error; }
}

async function fetchBytes(url) {
  const res = await fetch(url);
  if (!res.ok) throw new Error(res.status + " " + url.href);
  return res.arrayBuffer();
}
function dot(a,b) { return a[0]*b[0]+a[1]*b[1]+a[2]*b[2]; }
function cameraMatrix(eye,target,cam,aspect) {
  const cross = (a,b) => [a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];
  const unit = a => {
    const len = Math.hypot(...a);
    if (!(len>1e-8)) throw new Error("Degenerate camera");
    return a.map(x=>x/len);
  };
  if (![eye,target].every(a=>a?.length===3 && Array.from(a).every(Number.isFinite))) throw new Error("Invalid camera");
  const back = unit(Array.from(eye,(x,i)=>x-target[i]));
  const right = unit(cross(cam.up,back)), up = cross(back,right);
  const {near,far,ortho,fov} = cam;
  const sy = ortho ? 2/ortho : 1/Math.tan(fov*Math.PI/360);
  const z = (ortho ? 1 : far)/(near-far);
  const vp = [];
  for (let i=0;i<4;i++) {
    const axis = v => i<3 ? v[i] : -dot(v,eye);
    const d = axis(back);
    vp.push(axis(right)*sy/aspect, axis(up)*sy, z*(d+(i===3?near:0)), ortho ? Number(i===3) : -d);
  }
  return {back,vp};
}
