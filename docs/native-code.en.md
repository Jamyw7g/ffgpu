# Compiling .ff into a native project

[Chinese](native-code.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

If your application already owns a Metal, OpenGL, Vulkan, D3D12 or WebGPU device, compile `.ff` into shaders and host code at build time. Your application allocates resources, caches pipelines, submits commands and controls synchronization. **The deployed app runs without linking FFGPU.** For tensors, pixels or depth with minimal setup, use [`gpu.run`](integration.en.md).

## One program for all five targets

[affine.ff](../examples/affine.ff) takes five floating-point numbers.

```ff
x = input(5)
relu(x * 2 + 1)
```

Running it with `[-3, -1, 0, 2, 5]` gives `[0, 0, 1, 5, 11]`. Only the input shape is needed at compile time. You can change the values for every dispatch.

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

When building from source, run `cargo build --locked --release` first. If your build machine only needs offline compilation, the following two lines are sufficient. This build supports `check` and `compile` without loading a graphics runtime. It works with every `compile` command in this guide.

```sh
cargo build --locked --release --no-default-features --bin ffgpu --target-dir target/compiler
target/compiler/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

**For precompiled packages**, create a `target` directory in the extracted root and skip code generation. Substitute `out/direct/affine`, `out/direct/gradient` and `out/studio-shaders` for `out/gen/affine`, `out/gen/gradient` and `out/gen/studio` respectively. Windows users can use `out\direct\affine` with embedded DXIL.

| Target | Generated shaders | Host entry point |
|---|---|---|
| [Metal](#metal) | MSL source | `ff_affine::metal::encode` in `affine.metal.hpp` |
| [OpenGL](#opengl) | GLSL 4.30 for compute, 4.10 for graphics | `ff_affine::opengl::encode` in `affine.opengl.hpp` |
| [Vulkan](#vulkan) | SPIR-V binary | `ff_affine::vulkan::encode` in `affine.vulkan.hpp` |
| [D3D12](#d3d12) | HLSL 2018 and optional DXIL | `ff_affine::d3d::encode` in `affine.d3d.hpp` |
| [WebGPU](#webgpu) | WGSL source | `load(device)` exported by `program.mjs` |

`--cpp NAME` generates a C++17 header per selected native target. Use 1–80 characters starting with an ASCII letter. Letters, digits and single underscores are allowed. Give each program a distinct name to include multiple headers in a translation unit. The manifest records `cpp.namespace` and `cpp.headers`. Omit `--cpp` for `-t webgpu` alone. The compiler emits an ES module automatically.

### Files to deploy

- **Generated C++ code** embeds entry points, bindings, dispatch parameters and shaders in the header. Compute needs no other files. Images take host-provided textures. Scenes also need [meshes, textures and constants](#3d-scenes). Regenerate the header and rebuild the host after editing the source.
- **Existing shader loaders** can omit `--cpp` and build pipelines from the [manifest and shader files](backends.en.md). Compile MSL, GLSL and HLSL with your own toolchain. FFGPU produces SPIR-V directly and can generate DXIL with DXC installed.
- **WebGPU** needs `program.mjs`, the manifest, WGSL and resources from the export directory. Export just WebGPU to keep unrelated files out of the deployment.

## Metal

The [complete Objective-C++ compute example](../examples/compiled/metal.mm) uses system Metal and Foundation. On macOS, run these commands from the repository root.

To skip the Rust build, open the [playground](https://jamyw7g.github.io/ffgpu/en.html#playground), compile the default compute example for Metal and download the ZIP. Extract `affine.metal.hpp` and its companion files into `out/gen/metal/`, run `mkdir -p target` and start with the `clang++` command below.

```sh
target/release/ffgpu compile examples/affine.ff -t metal --cpp affine -o out/gen/metal
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/metal examples/compiled/metal.mm \
  -framework Metal -framework Foundation -o target/compiled-metal
target/compiled-metal
```

You can replace `-Iout/gen/metal` with `-Iout/gen/affine` or the bundle's `-Iout/direct/affine`. The expected output is `0 0 1 5 11`. Here is a complete function for an existing encoder. Allocate buffers according to `slot_bytes`, write input to the buffer at `inputs[0].slot` and call `make_pipelines` at initialization.

```cpp
#import "affine.metal.hpp"
namespace op = ff_affine::metal;

void encode_affine(id<MTLComputeCommandEncoder> encoder,
                   const op::Pipelines& pipelines, const op::Buffers& buffers) {
    op::encode(encoder, pipelines, buffers);
}
```

`buffers[op::output_slot]` holds the result and can feed another operator. Wait for completion only for CPU readback, as the standalone example does to print its output. The example assumes a serial compute encoder and tracked resources. For each kernel, `encode` sets the pipeline, buffers, dynamic threadgroup memory and dispatch size. The generated helper compiles embedded MSL. Cache the resulting pipelines in the application.

## OpenGL

The [complete image example](../examples/compiled/opengl.cpp) creates a macOS OpenGL 4.1 context using CGL and draws a [gradient](../examples/gradient.ff). The host owns the context and window system. On another platform, include your GL loader before the generated header and make a context current on the calling thread.

```sh
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t opengl --cpp gradient -o out/gen/gradient
clang++ -O2 -std=c++17 -Iout/gen/gradient examples/compiled/opengl.cpp \
  -framework OpenGL -o target/compiled-opengl
target/compiled-opengl
```

Expect `640 x 360, first pixel 0 0 89 255`. For an existing render loop, create `auto program = ff_gradient::opengl::make_program(ff_gradient::opengl::picture)` once. Bind an output-sized RGBA8 framebuffer and use an empty VAO. Call `ff_gradient::opengl::encode(program, vao, {})`. For filters, pass a texture array in `inputs` order as the last argument. The helper sets GL draw state. Restore any state needed by subsequent draws.

**Compute shaders require OpenGL 4.3.** The system OpenGL 4.1 on macOS runs images and 3D. Use Metal or Vulkan for compute there. This function requires an existing OpenGL 4.3 context and loader. At initialization call `make_program` for each `kernels[i]` and allocate SSBOs with the sizes in `slot_bytes`.

```cpp
#include "affine.opengl.hpp"
namespace op = ff_affine::opengl;

void run_affine(const op::Pipelines& programs, const op::Buffers& buffers) {
    op::encode(programs, buffers);
}
```

Generated code binds SSBOs, calls `glDispatchCompute` and inserts storage and buffer update barriers at each stage. For other output uses, add barriers appropriate to the next access.

## Vulkan

To use the [playground](https://jamyw7g.github.io/ffgpu/en.html#playground), compile the default compute example for Vulkan and extract the ZIP into `out/gen/affine/`. The generated `affine.vulkan.hpp` includes the SPIR-V. Create the `target` output directory before building the example below.

The [complete Vulkan example](../examples/compiled/vulkan.cpp) uses Vulkan-Hpp to create devices and resources. The generated header itself needs only the Vulkan C headers. The example requires Vulkan 1.1 and a compute queue. Set `VULKAN_SDK` to a directory containing `include` and `lib`. Omit the two search paths and `rpath` if Vulkan is already on the system paths.

```sh
clang++ -O2 -std=c++17 -Iout/gen/affine -I"$VULKAN_SDK/include" examples/compiled/vulkan.cpp \
  -L"$VULKAN_SDK/lib" -lvulkan -Wl,-rpath,"$VULKAN_SDK/lib" -o target/compiled-vulkan
target/compiled-vulkan
```

On macOS, configure a Vulkan Loader and MoltenVK. The macOS arm64 bundle includes a built example and runtime libraries. Run `scripts/ffgpu-vulkan compiled` and expect `0 0 1 5 11`.

Each kernel has a pipeline, a layout and a descriptor set. `shader.code` is aligned SPIR-V, `shader.bytes` is its size and `shader.entry` is its entry point. Call `ff_affine::vulkan::update(device, pipelines, buffers)` after creating or replacing buffers. Record commands with `ff_affine::vulkan::encode(cmd, pipelines)`. The helper handles dependencies between kernels. The application handles uploads, downstream reads, cross-queue synchronization and image layout transitions.

## D3D12

The [complete D3D12 example](../examples/compiled/d3d12.cpp) consumes DXIL directly. Use a Visual Studio x64 developer command prompt. Add `dxc.exe` to `PATH` to export your own program.

```bat
target\release\ffgpu.exe compile examples\affine.ff -t d3d --cpp affine --dxc dxc -o out\gen\d3d
scripts\build-native.cmd --compiled out\gen\d3d
target\release\compiled-d3d12.exe
target\release\compiled-d3d12.exe --warp
```

With precompiled headers run `scripts\build-native.cmd --compiled`. The Windows x64 bundle includes an executable. The example requires Shader Model 6.0. Use `--warp` to select the software device.

Use `root_parameter` for each kernel to create root descriptors and supply SRVs and UAVs in binding order. Pass current resource states to `encode(list, pipelines, buffers, states)`. It records transitions, UAV barriers and dispatches and updates `states`. Without `--dxc` the header supplies HLSL and target profiles for host compilation. The sample checks for DXIL at compile time. Cross-linking and DXC checks passed. Windows execution on D3D12 hardware and WARP is still unverified.

## WebGPU

```sh
target/release/ffgpu compile examples/affine.ff -t webgpu -o out/gen/web
python3 -m http.server 8000 --bind 127.0.0.1
```

Open `http://127.0.0.1:8000/` in a WebGPU-capable browser and run this code in the developer console. For the precompiled bundle change the path to `./out/direct/affine/program.mjs`.

```js
const {load} = await import("./out/gen/web/program.mjs");
const adapter = await navigator.gpu.requestAdapter();
if (!adapter) throw new Error("No WebGPU adapter");
const device = await adapter.requestDevice();
const op = await load(device);
try {
  const y = await op.run({x: new Float32Array([-3, -1, 0, 2, 5])});
  console.log([...y]); // [0, 0, 1, 5, 11]
} finally {
  op.destroy();
  device.destroy();
}
```

Pass an existing `GPUDevice` to `load(device)` and release the device when the app shuts down. Node and virtual file systems can use `load(device, readBytes)`. The reader takes a URL and returns bytes asynchronously. See the [module tests for all three program kinds](../tests/modules.mjs). To run `.ff` source directly in the browser, use the [WebAssembly SDK](integration.en.md#webgpu).

## 3D scenes

The [Metal](../examples/compiled/scene.mm) and [OpenGL](../examples/compiled/scene_gl.mm) scene examples upload meshes, constants and material textures from [studio.ff](../examples/studio.ff) to an existing device, create color and depth attachments and resolve antialiasing. Both consume the same binary resources and write a PNG and a row-major little-endian `f32` depth file.

```sh
target/release/ffgpu compile examples/studio.ff -t metal,opengl --cpp studio --size 1280x768 --aa 4 -o out/gen/studio
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/studio examples/compiled/scene.mm \
  -framework Metal -framework Foundation -framework ImageIO -framework CoreGraphics -o target/compiled-scene
target/compiled-scene out/gen/studio out/studio-native.png out/studio-native.f32

clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/studio examples/compiled/scene_gl.mm \
  -framework OpenGL -framework Foundation -framework ImageIO -framework CoreGraphics -o target/compiled-scene-gl
target/compiled-scene-gl out/gen/studio out/studio-gl.png out/studio-gl.f32
```

The example issues nine indexed draws into 2560×1536 attachments and outputs 1280×768. Deploy `*.vertices`, `*.indices`, `*.uniform` and `*.rgba`. Each native target header includes the following information.

1. `programs` holds vertex and fragment shaders including custom ones. `attributes` and `vertex_stride` specify the vertex layout. Indices are unsigned 32-bit integers.
2. `meshes`, `textures` and `draws` give filenames, sizes and draw order. Iterate over `draws`, set the pipeline and resources and call `encode_draw`. Preserve transparent object order and the `blend` and `depth_write` settings per draw.
3. Allocate RGBA8 and Depth32Float at `raster_width` by `raster_height`. When `needs_resolve` is true, start a second pass at the output dimensions and call `encode_resolve` to average colors and retain the nearest depth. The same host path handles single sampling and supersampling.
4. Reuse pipelines and meshes for interactive scenes and update constants per frame. `uniform_offsets::time`, `uniform_offsets::model` and `uniform_offsets::view_projection` are byte offsets relative to each draw's constants. See [3D resources](scene.en.md) for the full layout and texture bindings. The examples read back to save files. A renderer can consume GPU textures directly.

## Tuning and validation

```sh
target/release/ffgpu bench examples/linear.ff --device metal --samples 11 -t metal --cpp linear -o out/tuned
```

Offline compilation chooses a static plan. `bench` checks compute candidates on the device and selects a primary plan from measurements. Results vary with chips, shapes and drivers. `--variants` writes alternatives into the manifest. Generated C++ headers use the primary plan to avoid repeating the search at startup.

- `slot_bytes` specifies the capacity per slot. For each `inputs` entry with a non-null `literal`, copy `count` floats from that address. The caller supplies other inputs by `name`. Read `output_shape`, `output_slot` and `output_bytes` to locate the result. The output slot can be anywhere.
- On macOS, run [`scripts/check-compiled`](../scripts/check-compiled) from the project root to regenerate headers and build and run native samples. Add `--vulkan` with an SDK and driver installed. Set `FFGPU=target/compiler/release/ffgpu` to use the compiler-only binary.
- The [multi-stage test](../tests/compiled.mm) loads literals for matrix multiplication and softmax, connects two image passes in one command buffer and checks the results. On Windows use `scripts\check-d3d12.cmd`. For WebGPU use `node tests/modules.mjs`. See [validation](validation.en.md) for full coverage.
