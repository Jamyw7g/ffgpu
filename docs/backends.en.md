# One .ff program, five backends

[Chinese](backends.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

When you use [Runtime](integration.en.md), FFGPU manages the GPU device, memory, pipelines and scheduling. For an existing native project, `ffgpu compile` generates shaders, a binding manifest and resources from the same `.ff` file. The examples below load only the export directory and run without linking FFGPU. Both approaches handle tensors, images and 3D scenes.

- [Generate native host code](native-code.en.md) · [Call the runtime from an app](integration.en.md)
- [First run](#first-run) · [Choosing an approach](#choosing-an-approach) · [Metal kernel measurements](#metal-kernel-measurements)
- [Metal](#metal) · [OpenGL](#opengl) · [Vulkan](#vulkan) · [Direct3D 12](#direct3d-12) · [WebGPU](#webgpu)
- [Images](#image-programs) · [Compute](#tensor-computation) · [Real-time integration](#real-time-integration) · [Troubleshooting](#troubleshooting)

## First run

Run commands from the project or extracted package root. `target/release/ffgpu` reads `.ff` source. The standalone macOS host, `target/ffgpu-native`, reads an export directory. It links neither FFGPU nor wgpu.

The **macOS arm64 binary bundle** includes both executables. Run these four lines directly. For source builds run `cargo build --release --locked` and `scripts/build-native` first. Windows users can jump to [Direct3D 12](#direct3d-12).

```sh
target/release/ffgpu run examples/studio.ff --device metal --size 1280x768 --verify -o out/direct.png
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t metal,opengl -o out/demo
target/ffgpu-native metal out/demo -o out/metal.png --depth-raw out/metal.f32
target/ffgpu-native opengl out/demo -o out/opengl.png --depth-raw out/opengl.f32
```

The first command renders an image and the second exports files. The last two use separate APIs to load the same model, materials and shader package. `out/metal.f32` occupies `1280 * 768 * 4 = 3932160` bytes. Add `--depth-out out/depth.png` to the first command for a depth preview.

![Still life with a ceramic vase, metal and custom shaders](studio.png)

To load just one model, create `examples/first.ff` with this line. Model paths are relative to the source file.

```ff
draw("models/vase.glb")
```

Replace `examples/studio.ff` with `examples/first.ff`. You can also use the included [vase.ff](../examples/vase.ff) or pass `examples/models/vase.glb`, a `.gltf` file or an `.obj` file directly.

### Selecting a device or an export target

| Program | Direct execution | Export for an existing host |
|---|---|---|
| Compute | `ffgpu run examples/affine.ff --data @examples/affine.json` | `ffgpu compile examples/affine.ff -t metal -o out/op` |
| Image | `ffgpu run examples/gradient.ff -o out/gradient.png` | `ffgpu compile examples/gradient.ff -t opengl -o out/picture` |
| 3D | `ffgpu run examples/ball.ff -o out/ball.png` | `ffgpu compile examples/ball.ff -t all -o out/ball` |

`--device` selects the current process's device. To verify a backend, request it explicitly and add `--verify`. With `auto`, device initialization failure can trigger a CPU fallback. `-t` or `--target` determines which files to generate. Export D3D12 on a Mac or Metal on Windows. Only execution requires the corresponding driver. JavaScript creates the WebGPU device, so the CLI has no `--device webgpu`.

**After editing exported shaders**, run the corresponding standalone host. `ffgpu run examples/studio.ff` processes the source again and ignores edits to `out/demo`. Compiling to the same directory overwrites matching filenames. Use a separate directory per build to avoid mixing a new manifest with an old DXIL index.

## Choosing an approach

| Consideration | Direct FFGPU | FFGPU export with a native host | Handwritten Metal, GLSL, HLSL or WGSL |
|---|---|---|---|
| Device and frame loop | CLI or FFGPU session | Your application | Your application |
| Editing | Edit `.ff` and run | Edit `.ff`, export again and update affected pipelines | Edit platform shaders and bindings |
| Portability | Same formulas and scenes, runtime device selection | Shared shader logic with a host per API | Depends on the project and cross-compilation tools |
| Optimization | Tensor fusion, slot reuse, benchmarks and caching | Static plan by default, optional variants or a measured compute plan | Application, driver and shader toolchain |
| Transfers | CLI reads back results. Rust graphics APIs can retain GPU textures. | Reuse textures, buffers, frame graphs and queues | Full application control |
| Constraints | Supported types, operators, materials and render states | Manifest layouts, binding, coordinate and synchronization rules | Handle bounds, numerics, synchronization, lifetime and compatibility |
| Debugging | CPU comparisons and tuning reports | Inspect the manifest and capture engine frames | Direct mapping to your own low-level code |
| Best fit | Learning, prototypes, batch rendering, cross-platform tools | Existing engines, video pipelines or renderers | Profiled hotspots, platform-specific features, custom pipelines |

**To get started**, write the first version with FFGPU and keep CPU reference results. With an existing engine, add `ffgpu compile` to the asset build. Profile the application before replacing individual stages. For instance, an iOS app can retain its Metal frame loop while using generated filters or materials.

Handwritten native shaders give easier access to specialized hardware features such as custom threadgroup collaboration, mixed precision and unusual render states. FFGPU tensors are fixed-shape, contiguous, row-major `f32`. Scenes primarily use static meshes. Skeletal animation, automatic shadow maps and arbitrary thread synchronization are outside the current feature set. See [language](language.en.md) and [scenes](scene.en.md) for details.

### Exporting the same scene for five targets

```sh
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-all
```

Omitting `-t` selects all five targets. With DXC installed, add `--dxc dxc` for DXIL. The binary bundle's `out/studio-shaders` includes all five targets, available generic variants and DXIL. The following hosts can load it directly.

| Target | A vase surface program in [studio.ff](../examples/studio.ff) | Loader |
|---|---|---|
| `metal` | `program3.vert.metal`、`program3.frag.metal` | [metal.hpp](../examples/native/metal.hpp) |
| `opengl` | `program3.vert`、`program3.frag` | [opengl.hpp](../examples/native/opengl.hpp) |
| `vulkan` | `program3.vert.spv`、`program3.frag.spv` | [vulkan_scene.hpp](../examples/native/vulkan_scene.hpp) |
| `d3d` | `program3.vert.hlsl` and `program3.frag.hlsl`, optionally with matching `.dxil` files | [d3d12.hpp](../examples/native/d3d12.hpp) |
| `webgpu` | `program3.vert.wgsl`、`program3.frag.wgsl` | [scene.mjs](../runtime/scene.mjs) |

These indices are specific to this example. Use `draws[i].program` to find `programs[index].stages`. For each stage, select the target from `shaders` and read `file` and `entry`. Read `binary` for precompiled DXIL. Avoid hard-coding `program3` or `main`. Entry points can vary by target.

### Render attachments and antialiasing

Check `resolve` on the scene package. A null value means one geometry pass. Otherwise, allocate sampleable temporary color and depth attachments at `resolve.width` by `resolve.height` and draw all meshes in manifest order. Use the vertex and fragment shaders in `resolve.stages` to sample temporary color and depth and draw a fullscreen triangle at output size. For this single-sample resolve pipeline, set depth comparison to `always`, enable depth writes and disable blending. The mesh examples show the first pass. Full hosts include the second pass. See [sampling rules](scene.en.md#dimensions-and-antialiasing). Use `--aa 1` for a package requiring just the first pass.

### Data for one draw

Consider the fifth draw of the still life. Indices are zero-based.

| Manifest field | Example value | Host action |
|---|---|---|
| `draws[4].mesh` | `4` | Upload `mesh4.vertices` and `mesh4.indices` and read 45,696 from `meshes[4].index_count` |
| `draws[4].program` | `3` | Select the vertex and fragment programs above |
| `draws[4].uniform` | `draw4.uniform` | Bind 560 bytes at slot 0 in both vertex and fragment stages |
| `draws[4].textures[0]` | `binding=1`, `texture=0` | Create the base color texture using the dimensions and file in `textures[0]` |
| `draws[4].depth_write`, `blend` | `true`, `false` | Write depth and disable blending |

The stride is 64 bytes. Position, normal, UV, color and tangent have offsets 0, 12, 24, 32 and 48, with 3, 3, 2, 4 and 4 `f32` components respectively. Use `uint32` indices. Create RGBA8 UNORM color and D32F depth targets. Clear once as specified in the manifest, then process `draws` in order. This example uses nine draws and 93,682 triangles. Create each reused program once. See [bindings and alpha blending](scene.en.md#compiling-to-five-backends).

## Metal

**Existing Mac or iOS apps** can ship the export directory and their own loader. The example executable uses macOS frameworks. For iOS, integrate the Metal parts of [metal.hpp](../examples/native/metal.hpp) with your device and render targets. The macOS CGL and CLI entry points are optional host components.

```sh
target/release/ffgpu compile examples/wave.ff --size 1001x601 -t metal --variants -o out/wave-metal
target/ffgpu-native metal out/wave-metal --time 0.6 -o out/wave-metal.png
target/ffgpu-native metal out/wave-metal --time 1.2 --generic -o out/wave-generic.png
```

Both draws reuse one on-disk package. `--time` edits only the `uniform.offsets.time` field of each in-memory constant block, currently at byte 204. `--generic` prefers generic code and reuses the default pair when there is no separate generic version.

### Creating a pipeline from .metal

Include [package.hpp](../examples/native/package.hpp) and [metal.hpp](../examples/native/metal.hpp) in your Objective-C++ project. This example obtains the two shader functions for a draw from the manifest. It assumes an existing `id<MTLDevice> device` and `out/wave-metal` in the working directory.

```objc
NSString *dir = @"out/wave-metal";
ScenePackage scene(dir, json(dir, @"manifest.json"));
Dict draw = scene.draws[0];
auto vs = metalFunction(device, dir, scene.code(draw, 0, @"metal"));
auto fs = metalFunction(device, dir, scene.code(draw, 1, @"metal"));
auto desc = [MTLRenderPipelineDescriptor new];
desc.vertexFunction = vs;
desc.fragmentFunction = fs;
desc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
desc.depthAttachmentPixelFormat = MTLPixelFormatDepth32Float;
```

`metalFunction` reads the source, uses the [Metal source compilation API](https://developer.apple.com/documentation/metal/mtldevice/makelibrary%28source%3Aoptions%3A%29) to build a library, then looks up `entry`. This path needs no prebuilt `.metallib`. Separate libraries for the two stages avoid entry point collisions. Set `desc.vertexDescriptor` to match the vertex layout above, specify the render target formats and blend state, then create and cache the pipeline.

### Encoding draws

The encoder already has the matching pipeline, depth state and targets. `uniforms`, `vertices` and `indices` are populated `MTLBuffer` objects. The order of `textures` follows the manifest's texture array.

```objc
[encoder setVertexBuffer:uniforms offset:0 atIndex:0];
[encoder setFragmentBuffer:uniforms offset:0 atIndex:0];
[encoder setVertexBuffer:vertices offset:0 atIndex:1];
for (Dict t in draw[@"textures"]) {
    [encoder setFragmentTexture:textures[number(t[@"texture"])] atIndex:number(t[@"binding"])];
}
Dict mesh = scene.meshes[number(draw[@"mesh"])];
[encoder drawIndexedPrimitives:MTLPrimitiveTypeTriangle
                   indexCount:number(mesh[@"index_count"])
                    indexType:MTLIndexTypeUInt32
                  indexBuffer:indices
            indexBufferOffset:0];
```

[Apple's indexed draw API](https://developer.apple.com/documentation/metal/mtlrendercommandencoder/drawindexedprimitives%28type%3Aindexcount%3Aindextype%3Aindexbuffer%3Aindexbufferoffset%3A%29) takes the number of index elements. Convert byte lengths to counts before passing `indexCount`. The standalone example uses a blit to read back private targets and removes row padding. A real-time app can keep using the textures directly and skip readback and PNG encoding.

## OpenGL

```sh
target/release/ffgpu compile examples/paint.ff -t opengl --size 960x540 -o out/paint-gl
target/ffgpu-native opengl out/paint-gl --time 0.5 -o out/paint-gl.png
```

[paint.ff](../examples/paint.ff) combines vertex displacement, texture sampling, normal mapping and rim lighting. Both `.vert` and `.frag` contain GLSL 4.10 source. The standalone app creates a CGL context and an offscreen FBO. Existing OpenGL applications can use their current context.

1. Call `glShaderSource`, `glCompileShader` and `glAttachShader` for each stage, then [glLinkProgram](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glLinkProgram.xml). Check compilation and link logs.
2. Use `glVertexAttribPointer` for locations 0–4, bind the vertex and index buffers and map every active uniform block to binding point 0.
3. Use `samplers` in the fragment manifest to map binding numbers to uniform names. Call `glActiveTexture`, `glBindTexture` and `glUniform1i`. Texture order comes from the manifest.
4. Set depth writes and blending for each draw and submit indexed triangles with `glDrawElements`.

```cpp
glUseProgram(program);
GLint blocks = 0;
glGetProgramiv(program, GL_ACTIVE_UNIFORM_BLOCKS, &blocks);
for (int i = 0; i < blocks; ++i)
    glUniformBlockBinding(program, i, 0);
glBindBufferBase(GL_UNIFORM_BUFFER, 0, uniformBuffer);
glBindVertexArray(meshVAO);
glDepthMask(writeDepth ? GL_TRUE : GL_FALSE);
glDrawElements(GL_TRIANGLES, indexCount, GL_UNSIGNED_INT, nullptr);
```

See [glProgram, glPicture and glScene](../examples/native/opengl.hpp) for complete code. Exported GLSL already adapts coordinates. The first row from `glReadPixels` corresponds to the top of the output image in this example. When drawing directly to a window, check its Y convention and avoid flipping textures and readbacks twice.

On macOS, CGL supports the OpenGL 4.1 graphics examples here. Compute requires [OpenGL 4.3 dispatch](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glDispatchCompute.xml). For new macOS projects consider Metal first. See [Apple's OpenGL platform notes](https://developer.apple.com/library/archive/documentation/GraphicsImaging/Conceptual/OpenGL-MacProgGuide/opengl_intro/opengl_intro.html). Both `ffgpu run examples/gradient.ff --device opengl -o out/gradient-gl.png` and `ffgpu run examples/ball.ff --device opengl -o out/ball-gl.png` use CGL directly. Check the version and rendering limits with `ffgpu info --backend opengl`.

## Vulkan

The **macOS arm64 binary bundle** ships a local Vulkan Loader and MoltenVK. These two commands use FFGPU and the standalone Vulkan host respectively. The launcher sets driver paths only for its child process.

```sh
scripts/ffgpu-vulkan run examples/studio.ff --size 1280x768 --verify -o out/vk-direct.png
scripts/ffgpu-vulkan native out/studio-shaders -o out/vk.png --depth-raw out/vk.f32
```

**To build from source** on macOS, configure `VULKAN_SDK`, the Loader and a working ICD. `scripts/build-native --vulkan` uses the SDK's `include/` and `lib/`. Exporting `.spv` alone needs neither the `moltenvk` feature nor a Vulkan driver.

```sh
cargo build --release --locked --features moltenvk
scripts/build-native --vulkan
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t vulkan -o out/studio-vk
target/ffgpu-native vulkan out/studio-vk -o out/studio-vk.png
```

[SPIR-V](https://docs.vulkan.org/guide/latest/what_is_spirv.html) is a binary intermediate representation. The example reads 32-bit words via Vulkan-Hpp and creates a `VkShaderModule`. Supply `codeSize` in bytes and use the manifest's `entry` for the shader stage's `pName`. The example selects a Vulkan 1.1 or newer device.

- [vulkan.hpp](../examples/native/vulkan.hpp) creates the instance, device, queue, GPU memory and images and enables portability extensions when available.
- [vulkan_scene.hpp](../examples/native/vulkan_scene.hpp) uses descriptor set 0. Binding 0 is a `UNIFORM_BUFFER` shared by both stages. Other scene textures use `SAMPLED_IMAGE` with direct texel reads and no separate sampler. Viewport height is positive. Depth spans 0 to 1.
- [vulkan_picture.hpp](../examples/native/vulkan_picture.hpp) draws a fullscreen triangle without a vertex buffer. [compute.hpp](../examples/native/compute.hpp) illustrates storage buffers and memory barriers between stages.

For Linux or Windows, reuse the Vulkan-Hpp resources and pipeline logic with your own file and JSON readers. The included loader uses Foundation and its build script targets macOS.

## Direct3D 12

The **Windows x64 binary bundle** includes precompiled DXIL and two independent entry points. Use these PowerShell commands.

```powershell
.\target\release\ffgpu.exe run examples\studio.ff --device d3d --size 1280x768 --verify -o out\direct.png
.\target\release\ffgpu-d3d12.exe out\affine --tensor 'x=-3,-1,0,2,5'
.\target\release\ffgpu-d3d12.exe out\sunset-shaders -o out\sky.png
.\target\release\ffgpu-d3d12.exe out\lens-shaders -i out\sky.png -o out\glass.png
.\target\release\ffgpu-d3d12.exe out\studio-shaders -o out\dx12.png --depth-raw out\dx12.f32
```

**To compile your own DXIL**, install [DXC](https://github.com/microsoft/DirectXShaderCompiler). With the source package, first run `cargo build --release --locked` and `scripts\build-native.cmd` in a Visual Studio x64 developer shell. Existing DXIL runs independently of the DXC installation.

```powershell
.\target\release\ffgpu.exe compile examples\affine.ff -t d3d --dxc dxc -o out\affine-dx12
.\target\release\ffgpu-d3d12.exe out\affine-dx12 --tensor 'x=1,2,3,4,5'
.\target\release\ffgpu.exe compile examples\gradient.ff --size 640x360 -t d3d --dxc dxc -o out\gradient-dx12
.\target\release\ffgpu-d3d12.exe out\gradient-dx12 -o out\gradient-dx12.png
.\target\release\ffgpu.exe compile examples\wave.ff -t d3d --variants --dxc dxc -o out\wave-dx12
.\target\release\ffgpu-d3d12.exe out\wave-dx12 --time 0.6 -o out\wave.png
.\target\release\ffgpu-d3d12.exe out\wave-dx12 --generic --warp -o out\wave-warp.png
```

- The CLI target is `d3d`. The compiler emits HLSL 2018 by default. Adding `--dxc dxc` writes `.dxil` files and a `program.dx12` resource index. Scenes also include `scene.dx12` and `generic.dx12`. If no separate generic program was compiled, both indices use the same shaders for that program. `--warp` selects a software device, so its frame rates measure software performance.
- An existing engine can read `binary` from `manifest.json`. To invoke DXC yourself, use `-HV 2018 -E ENTRY -T PROFILE -O3` with manifest entry points. Vertex, pixel and compute profiles are `vs_6_0`, `ps_6_0` and `cs_6_0` respectively.
- The [D3D12 scene pipeline](https://learn.microsoft.com/en-us/windows/win32/direct3d12/managing-graphics-pipeline-state-in-direct3d-12) uses `LOC0` through `LOC4` input semantics, constants at `b0` and textures at `t1` through `t5`, all in space 0. The 560-byte constant block fits in a 768-byte allocation aligned to 256 bytes. Set depth writes and blending per draw and use `DrawIndexedInstanced`.
- The [compute host](../examples/native/d3d12_compute.hpp) creates SRVs and UAVs by index and calls `Dispatch` per stage. `--tensor x=-3,-1,0,2,5` produces `[0,0,1,5,11]`. Supply `--tensor` once per input or use `--tensor x=@input.f32` for contiguous little-endian floats.
- The [graphics host](../examples/native/d3d12.hpp) reads resources, creates root signatures and draws. The [standalone program](../examples/native/d3d12.cpp) uses Windows Imaging Component for PNG I/O. Repeat `-i` for filters in input order. Supersampled scenes need a `resolve` pass. Use `--depth-raw` for output-sized float depth.

Windows x64 cross-compilation, DXC compilation and DXIL disassembly passed. HLSL also ran on Vulkan after DXC conversion to SPIR-V. Windows D3D12 execution remains unverified. Run `.\scripts\check-d3d12.cmd` or `.\scripts\check-d3d12.cmd --warp` in the bundle to exercise the actual driver.

## WebGPU

Pass your application's device to the generated [program.mjs](integration.en.md#webgpu). To preview a model, generate a standalone HTML file with the first command. To load separate shaders in an existing project, see the `compile` command and [web page example](../examples/native/webgpu.html).

```sh
target/release/ffgpu view examples/studio.ff examples/wave.ff -o out/view.html
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t webgpu -o out/web-studio
python3 -m http.server 8000 --bind 127.0.0.1
```

After starting a local server in the project root, open the [standalone loader](http://127.0.0.1:8000/examples/native/webgpu.html?scene=web-studio). The `scene` parameter selects a directory under `out/`. The page reads the manifest, WGSL and assets over HTTP. The binary package includes `studio-shaders`, `wave-shaders` and `triangle`. For a source build, generate the button targets with these commands.

```sh
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t webgpu -o out/studio-shaders
target/release/ffgpu compile examples/wave.ff --size 1001x601 -t webgpu --variants -o out/wave-shaders
target/release/ffgpu compile examples/shaders.ff --size 512x384 -t webgpu -o out/triangle
```

This code assumes a page in the project root with `<canvas></canvas>` and a module script.

```js
import {loadScene} from "./runtime/scene.mjs";

const adapter = await navigator.gpu?.requestAdapter();
if (!adapter) throw Error("WebGPU is unavailable");
const device = await adapter.requestDevice();
const scene = await loadScene(device, "./out/web-studio/manifest.json");
const canvas = document.querySelector("canvas");
canvas.width = scene.width;
canvas.height = scene.height;
const context = canvas.getContext("webgpu");
context.configure({device, format:"rgba8unorm", alphaMode:"opaque"});
scene.setTime(0.6);
scene.draw(context.getCurrentTexture());
window.addEventListener("pagehide", e => {
  if (!e.persisted) scene.destroy();
});
```

The example shows a play button based on the manifest's `animated` flag. Time starts at `scene.initialTime`. On every frame, get a fresh `getCurrentTexture()`, update `scene.setTime(seconds)` and call `scene.draw(...)`. Reuse the session and pipelines. The current [WebGPU loader](../runtime/scene.mjs) requires the manifest's dimensions and target format. For a BGRA8 swapchain, use `scene.draw()` to obtain an RGBA8 texture and sample it in the presentation pass. See [WebGPU canvas rules](https://www.w3.org/TR/webgpu/#canvas-context).

### Headless rendering in Node.js

[webgpu.mjs](../examples/native/webgpu.mjs) uses Node.js 22 or newer, Dawn and the same manifest. Browser pages run without npm packages.

```sh
npm install --prefix target/web-test --ignore-scripts webgpu@0.6.2
export FFGPU_DAWN="$PWD/target/web-test/node_modules/webgpu/index.js"
node examples/native/webgpu.mjs out/web-studio -o out/webgpu.png --depth-raw out/webgpu.f32
```

Options include `--time 0.6`, `--static` and `--generic`. By default, the loader can benchmark scene variants on the device. A standalone preview can display a static reference even when WebGPU is unavailable. Look for `Live WebGPU` to confirm live execution.

## Image programs

Render a sunset and add a glass sphere. The first step has no inputs. The second binds the sunset PNG as `image`.

```sh
target/release/ffgpu run examples/sunset.ff --device metal --size 1280x720 -o out/sunset.png
target/release/ffgpu run examples/lens.ff --device metal -i out/sunset.png -o out/lens.png
```

The same effect can be produced from exported files. The standalone host identifies an image package from `manifest.json`.

```sh
target/release/ffgpu compile examples/sunset.ff --size 1280x720 -o out/sky
target/release/ffgpu compile examples/lens.ff --size 1280x720 -o out/glass
target/ffgpu-native metal out/sky -o out/sky.png
target/ffgpu-native opengl out/glass -i out/sky.png -o out/glass.png
```

Here Metal draws the first image and OpenGL processes it. You can also run `scripts/ffgpu-vulkan native out/glass -i out/sky.png -o out/glass-vk.png`. For two-input programs such as `layers.ff`, pass `-i` twice in order. The standalone sample decodes via system ImageIO. Prefer RGBA8 PNG for pixel comparisons. Color management and alpha rounding for other encodings may differ from the CLI decoder.

An image program needs no meshes, indices or scene constants. Bind textures using `inputs[].binding` and submit three vertices. Use `drawPrimitives:vertexStart:vertexCount:` in Metal, `glDrawArrays(GL_TRIANGLES,0,3)` in OpenGL, `vkCmdDraw` in Vulkan and `DrawInstanced(3,1,0,0)` in D3D12. See [image exports](rendering.en.md) for straight alpha and color conventions.

In WebGPU you can chain the passes without intermediate PNG files. Assume an existing `device` and module paths relative to the project root.

```js
import {loadPicture} from "./runtime/render.mjs";

const sky = await loadPicture(device, "./out/sky/manifest.json");
const glass = await loadPicture(device, "./out/glass/manifest.json");
try {
  const texture = sky.draw();
  const rgba = await glass.run({image:texture});
  console.log(glass.width, glass.height, rgba.byteLength);
} finally {
  glass.destroy();
  sky.destroy();
}
```

`run` reads back to the CPU. To display the result, call `glass.draw({image:texture}, destination)` with a matching render target as `destination`.

## Tensor computation

[affine.ff](../examples/affine.ff) takes five numbers, doubles them, adds one and clamps negative values to zero.

```ff
x = input(5)
relu(x * 2 + 1)
```

```sh
target/release/ffgpu run examples/affine.ff --device metal --data @examples/affine.json --verify
target/release/ffgpu compile examples/affine.ff -o out/affine-demo
target/ffgpu-native metal out/affine-demo --data @examples/affine.json
target/ffgpu-native metal out/affine-demo --data '{"x":[1,2,3,4,5]}'
scripts/ffgpu-vulkan native out/affine-demo --data @examples/affine.json
```

The [input file](../examples/affine.json) provides `[-3,-1,0,2,5]`, producing `[0,0,1,5,11]`. The second inline input produces `[3,5,7,9,11]`. Reuse the package as long as the shape stays fixed. [predict.ff](../examples/predict.ff) includes its own data, matrix multiplication and softmax and runs without `--data`.

### Writing a custom executor

1. Allocate physical buffers from `slot_bytes`. Populate each slot using external data identified by `name` or literals from `values` in `inputs`. A slot's capacity can exceed the input size.
2. Process `stages` in order. Read `slot`, `binding`, `bytes` and `access` from `bindings`. Use the chosen stage's shader, `dispatch` and `workgroup` together. `dispatch` counts workgroups and `workgroup` counts threads per group.
3. Make writes visible to later stages. On completion, read `output.bytes` bytes from `output.slot` and interpret them using `output.shape`. Identity programs may have zero compute stages.

| Target | API calls |
|---|---|
| Metal | [metalCompute](../examples/native/compute.hpp) binds slots with `setBuffer`, allocates threadgroup memory according to `metal_threadgroup_bytes` and calls `dispatchThreadgroups` |
| Vulkan | [vulkanCompute](../examples/native/compute.hpp) maps set 0 bindings to `STORAGE_BUFFER`, uses the manifest for `vkCmdDispatch` and inserts memory barriers between dispatches |
| OpenGL 4.3+ | Compile `.comp` and use SSBOs with `glBindBufferRange`. Call `glDispatchCompute`. Use `GL_SHADER_STORAGE_BARRIER_BIT` between dependent dispatches and `GL_BUFFER_UPDATE_BARRIER_BIT` before readback |
| D3D12 | Load `.hlsl` or DXIL. Map raw read-only inputs to `tN` and writable buffers to `uN`. Add state transitions and UAV barriers and call `Dispatch` |
| WebGPU | [loadFFGPU](../runtime/webgpu.mjs) takes a manifest URL. `await model.run({x:new Float32Array([-3,-1,0,2,5])})` returns a flat array |

With a current OpenGL 4.3 context and a linked compute program, use this code for the first stage of `affine.ff`. The two SSBOs hold five inputs and five outputs. An application should read sizes and bindings from the manifest.

```cpp
glUseProgram(program);
glBindBufferRange(GL_SHADER_STORAGE_BUFFER, 0, input, 0, 5*sizeof(float));
glBindBufferRange(GL_SHADER_STORAGE_BUFFER, 1, output, 0, 5*sizeof(float));
glDispatchCompute(1, 1, 1);
glMemoryBarrier(GL_BUFFER_UPDATE_BARRIER_BIT);
glBindBuffer(GL_SHADER_STORAGE_BUFFER, output);
float values[5];
glGetBufferSubData(GL_SHADER_STORAGE_BUFFER, 0, sizeof(values), values);
```

This OpenGL compute snippet requires a 4.3 driver. The standalone macOS host provides compute entry points for Metal and Vulkan. See [Rust, C++ and JavaScript tensor examples](integration.en.md) for reusable sessions.

## Metal kernel measurements

What is the kernel cost of generating the same formula with FFGPU versus writing Metal by hand? This test uses `relu(2*x+y)` from [map.ff](../examples/map.ff). Two inputs and one output each contain 4,194,304 `f32` elements. All four implementations run in **one native Metal process**.

| Implementation on M4 Pro | Dispatch | Median GPU time | 25th to 75th percentile |
|---|---|---:|---:|
| FFGPU offline default | 128 threads, 4 values per thread | 203.10 µs | 202.33–206.37 µs |
| FFGPU tuned locally | 128 threads, 1 value per thread | 202.01 µs | 201.12–205.56 µs |
| Handwritten scalar Metal | 128 threads, 1 value per thread | 201.94 µs | 200.96–204.29 µs |
| Handwritten vector Metal | 128 threads, 4 values per thread | 203.00 µs | 202.00–212.85 µs |

The tuned plan and handwritten scalar kernel differed by about 0.07 µs, well within the variation of each measurement. There was no clear winner for this elementwise formula. The result applies only to this machine, these inputs and these two handwritten implementations. Benchmark matrix multiplication, complex materials, 3D frames and end-to-end latency separately.

[Raw samples and statistics](native-metal-m4-pro.json) · [Same-queue benchmark](../examples/native/compare_metal.mm) · [Handwritten Metal](../examples/native/map.metal)

### Reproducing the measurement

```sh
target/release/ffgpu compile examples/map.ff -t metal -o out/map-static
target/release/ffgpu bench examples/map.ff --device metal --samples 21 --no-cache --out out/map-tuned
clang++ -std=c++20 -O2 -fobjc-arc -framework Foundation -framework Metal examples/native/compare_metal.mm -o target/compare-metal
target/compare-metal out/map-static out/map-tuned > out/map-comparison.json
```

The benchmark verifies every output value and reuses the device, queue, three buffers and inputs. It rotates the order of the four implementations. Each implementation runs eight warmups, then 32 timed rounds, each with eight dispatches per command buffer. After completion, divide [GPU end time minus start time](https://developer.apple.com/documentation/metal/mtlcommandbuffer/gpuendtime) by the dispatch count. This table combines three runs for 96 samples per implementation.

The measurements isolate generated kernels by excluding device setup, compilation, first-run tuning, uploads, CPU verification and readback. To evaluate application costs, measure `prepare_ms`, `run_readback_ms` and steady-state frame times separately. `ffgpu bench` uses a different timing procedure. Keep its results separate. See [tuning and performance](performance.en.md).

### When tuning happens

| Workflow | Selection behavior |
|---|---|
| Default `compile` | Static choice from shape and program, independent of deployment device speed |
| Compute `bench --out DIR` | Measures on the current device and exports the selected schedule. Rerun after changes to hardware, drivers or shapes |
| Compute or scene `compile --variants` | Exports available alternatives. The standalone Metal, OpenGL, Vulkan and D3D12 examples do not run a tuner |
| `ffgpu run examples/ball.ff --bench 21 --verify` | Compares applicable generic and specialized plans on this device, checks against CPU and reports draw time |
| `ffgpu run examples/gradient.ff --bench 21 --verify` | Compares applicable 2D sampling implementations via wgpu. Offline image exports and macOS CGL images use static selection |
| WebGPU loader | Can measure compute and scene packages with alternatives on the target device. Automatic scene tuning has a pixel limit |

Tuning covers the compiler's legal candidates. Load, clock frequency and input distribution affect the result. There is no global optimum guaranteed across devices.

## Real-time integration

**For the FFGPU runtime**, C++ users can start with [scene.cpp](../examples/scene.cpp). This executable links `libffgpu.dylib`.

```sh
clang++ -std=c++17 -Iinclude examples/scene.cpp -Ltarget/release -lffgpu -Wl,-rpath,@loader_path/release -o target/scene-example
target/scene-example examples/studio.ff out/from-cpp.png metal
```

In C, create a session once with `ffgpu_scene_load` and update `ffgpu_scene_set_time` and `ffgpu_scene_set_camera` in a loop. `ffgpu_scene_render` reads back pixels and `ffgpu_scene_render_png` also encodes a file. The [Rust composition example](../examples/scene_filter.rs) keeps results on the GPU and feeds the 3D frame straight into a 2D outline pass.

**For an existing native engine**, separate offline builds, loading and frame work.

| When | Work |
|---|---|
| Asset build | Run `compile` and package the manifest, resources and required targets per platform. Load only trusted programs and models |
| Scene load | Parse the manifest and upload unique meshes and textures. Cache pipelines by program, target format, depth and blend state |
| Every frame | Update constants without overwriting in-flight buffers. Bind resources and submit in draw order |
| Camera change | Update view-projection, camera position and direction and sort transparent objects again. WebGPU provides `scene.setCamera` |
| Output | Keep GPU textures for presentation. Read back for screenshots, tests and offline work |
| Cleanup | Wait for relevant GPU work and reclaim pipelines, images, buffers and sessions |

The standalone examples create a device at startup and wait for completion to write PNGs. Process startup time includes work outside steady-state frames. Keep a persistent session for game loops.

## Troubleshooting

| Symptom | What to check |
|---|---|
| No image after `compile` | Run `ffgpu run examples/ball.ff -o out/ball.png` or pass the export directory to a standalone host |
| `Missing shader` | Confirm the manifest includes the target. Check Metal `entry` or OpenGL `samplers` |
| Edits to `.ff` have no effect on a standalone program | Run `compile` into a fresh directory and check the host's path |
| Inverted image, color shift or incorrect occlusion | Check Y flips, RGBA/BGRA, automatic sRGB conversion, column-major matrices, depth clear and `depth_write` |
| Correct shape but missing material | Compare each `draw.textures` entry with actual bindings, dimensions and file lengths |
| Missing `program.dx12` or `scene.dx12` | Recompile with `-t d3d --dxc dxc`. Older packages need new indices |
| Vulkan cannot find a device | Use `scripts/ffgpu-vulkan` in the bundle. For source builds check the SDK, Loader, ICD and `moltenvk` feature |
| Browser load failure | Serve the whole directory on localhost and inspect manifest, WGSL and binary requests in developer tools. A standalone `view` page can open offline |
| Comparing backend outputs | Follow [validation](validation.en.md) with pixel and depth tolerances. PNG compression differences can change file hashes |

More examples cover [3D scenes](scene.en.md), [image processing](rendering.en.md), [the tensor language](language.en.md) and [C, Rust and JS integration](integration.en.md).
