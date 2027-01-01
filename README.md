# FFGPU

**English** · [简体中文](README.zh.md) · [Website](https://jamyw7g.github.io/ffgpu/) · [Playground](https://jamyw7g.github.io/ffgpu/#playground) · [Contents](docs/README.md) · [Language reference](docs/language.md) · [Backend compatibility](docs/compatibility.md)

Write tensor operations, image filters and 3D scenes in one language. **Each `.ff` file has two entry points.** Call the runtime to get results directly. For an existing engine or compute stack, generate shaders and native calling code at build time.

| Goal | CLI | Application API | GPU owner |
|---|---|---|---|
| [Run directly](docs/integration.md) | `ffgpu run` | `gpu.run(program)` or `gpu.prepare(program)` for reuse | FFGPU runtime |
| [Compile for an existing application](docs/native-code.md) | `ffgpu compile -t all --cpp affine` | `program.export_cpp(...)` in C++, `Export::new(...).with_cpp(...)` in Rust, generated `program.mjs` for WebGPU | Your application |

| Program | Core expression | Direct result |
|---|---|---|
| [Compute](examples/affine.ff) | `relu(x * 2 + 1)` | Tensor shape and values |
| [Picture](examples/gradient.ff) | `rgb(u, v, 0.35)` | RGBA8 pixels |
| [3D](examples/ball.ff) | `draw(sphere(), rgb8(255, 114, 47))` | RGBA8 color and floating-point depth |

## 1. Call FFGPU in your application

Include [ffgpu.hpp](include/ffgpu.hpp) and link `libffgpu` for this C++17 example. One `Runtime` can execute all three program kinds. Prepare once and reuse the job with new data or camera settings.

```cpp
#include "ffgpu.hpp"

int main() {
    ffgpu::Runtime gpu;
    auto op = gpu.load("examples/affine.ff", {}, {{"x", {-3, -1, 0, 2, 5}}});
    auto y = op.run();                         // y->values = [0, 0, 1, 5, 11]
    op.write("x", {1, 2, 3, 4, 5});
    auto next = op.run();                      // [3, 5, 7, 9, 11]

    auto image = gpu.eval("rgb(u, v, 0.35)", {640, 360});
    auto scene = gpu.load("examples/ball.ff", {640, 360});
    auto frame = scene.run();                  // frame->rgba, frame->depth
    frame.save_png("ball.png");                // optional
    scene.filter("gray(image)");
    auto gray = scene.run();                   // no intermediate readback
}
```

[Complete C++ example](examples/direct.cpp) · [C API](include/ffgpu.h) · [Rust API](docs/integration.md#rust) · [Build and link](docs/integration.md#c-and-c)

Run `cargo build --release --locked` at the project root for a source build. Binary distributions can run these three commands directly. On Windows replace `target/release/ffgpu` with `.\target\release\ffgpu.exe` and quote `'@examples/affine.json'` in PowerShell.

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu run examples/gradient.ff --size 640x360 -o out/gradient.png
target/release/ffgpu run examples/ball.ff --size 640x360 -o out/ball.png --depth-out out/depth.png
```

The default chooses an available GPU and allows CPU fallback if device initialization fails. `--device gpu` requires a GPU. To select a backend explicitly, use `metal`, `vulkan`, `d3d`, `opengl` or `cpu`. Use `--verify` for a CPU reference check. Evaluate an expression with `ffgpu eval 'relu([-3, -1, 0, 2, 5] * 2 + 1)'`.

The CLI defaults to English. Run `target/release/ffgpu --lang zh --help` for Simplified Chinese. The same flag localizes subcommand help and summaries. The [manual](docs/README.md) covers the CLI and preview language settings.

## 2. Compile for native APIs at build time

`compile` creates no device and emits all five targets by default. Add `--cpp NAME` for C++17 headers containing native API calls. A WebGPU export always includes an importable JavaScript module.

```sh
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t opengl --cpp gradient -o out/gen/gradient
target/release/ffgpu compile examples/ball.ff --size 640x360 -t metal,opengl,webgpu --cpp ball -o out/gen/ball
```

Build the generated `affine.metal.hpp` into a Metal application. This application creates its own queue and buffers, calls `ff_affine::metal::encode` and prints `0 0 1 5 11`. It runs without FFGPU or a JSON parser.

```sh
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/affine examples/compiled/metal.mm \
  -framework Metal -framework Foundation -o target/compiled-metal
target/compiled-metal
```

[Build instructions for five APIs](docs/native-code.md) cover [Metal compute](examples/compiled/metal.mm), [OpenGL pictures](examples/compiled/opengl.cpp), [Vulkan compute](examples/compiled/vulkan.cpp), [D3D12 compute](examples/compiled/d3d12.cpp), [Metal scenes](examples/compiled/scene.mm), [OpenGL scenes](examples/compiled/scene_gl.mm) and [WebGPU modules](docs/native-code.md#webgpu).

With an existing shader loader, omit `--cpp` and use [`manifest.json`](docs/backends.md) to locate shaders, bindings and assets. D3D12 emits HLSL by default. Add `--dxc dxc` for DXIL. To build just the compiler, run `cargo build --release --locked --no-default-features --bin ffgpu --target-dir target/compiler`.

On macOS the [standalone host](examples/native/macos.mm) runs the exported files. Build it with `scripts/build-native` or use the one included in the macOS distribution.

```sh
target/ffgpu-native metal out/gen/affine --data @examples/affine.json
target/ffgpu-native opengl out/gen/gradient -o out/gl-gradient.png
target/ffgpu-native metal out/gen/ball -o out/metal-ball.png --depth-raw out/metal.f32
target/ffgpu-native opengl out/gen/ball -o out/gl-ball.png
```

`--device` selects a runtime device. `-t` selects compile targets, even on a machine that cannot execute them. macOS OpenGL 4.1 supports graphics. Compute shaders require OpenGL 4.3. The Windows package has been cross-compiled and still needs driver testing.

[Metal](docs/backends.md#metal) · [OpenGL](docs/backends.md#opengl) · [Vulkan](docs/backends.md#vulkan) · [D3D12](docs/backends.md#direct3d-12) · [WebGPU](docs/backends.md#webgpu) · [Comparison with handwritten code](docs/backends.md#choosing-an-approach) · [Metal measurements](docs/backends.md#metal-kernel-measurements)

## One program, two entry points

[ball.ff](examples/ball.ff) needs just one line.

```ff
draw(sphere(), rgb8(255, 114, 47))
```

The same `program` can run immediately or produce a package on disk or in memory.

```cpp
ffgpu::Runtime gpu;
auto program = ffgpu::Program::load("examples/ball.ff", {640, 360});
auto frame = gpu.run(program);
program.export_cpp("ball", "metal,opengl", "out/demo");
auto shaders = program.emit("metal,vulkan");
```

The [compiler-only C++ example](examples/compile.cpp) creates no `Runtime`. `emit` and `emit_cpp` return files in memory. `export_to` and `export_cpp` write directories. Methods ending in `_cpp` also generate calling code.

The [browser SDK](docs/integration.md#webgpu) offers both paths. Use `await gpu.run(source)` for direct calls and `compiler.compile(source, {target:"metal"})` for offline generation. Deploy a precompiled WebGPU package with `program.mjs` to omit the compiler. `view` is an optional preview command. Older `render`, `scene` and `build` commands still work.

## Render a 3D scene

![Still life rendered on Metal](docs/studio.png)

`draw("models/vase.glb")` reads geometry, materials and textures and supplies a camera, lighting and depth. The [full scene](examples/studio.ff) also uses custom vertex and fragment expressions. See [antialiasing and size limits](docs/scene.md#dimensions-and-antialiasing) for sample counts and the 16,384-pixel per-axis cap.

```sh
target/release/ffgpu eval 'draw(sphere(), rgb8(255,114,47))' -o out/ball.png
target/release/ffgpu run examples/models/vase.glb -o out/vase.png
target/release/ffgpu view examples/models/vase.glb -o out/vase.html
target/release/ffgpu run examples/studio.ff --size 1440x864 --depth-out out/depth.png -o out/studio.png
target/release/ffgpu run examples/wave.ff --time .6 -o out/wave.png
target/release/ffgpu check examples/studio.ff
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-demo
```

The macOS arm64 package contains a Vulkan Loader and MoltenVK under `target/vulkan`. Try `scripts/ffgpu-vulkan run examples/studio.ff --verify -o out/vk.png`. On Windows x64 run `scripts\check-d3d12.cmd` to verify the driver. Both packages include a CLI, C ABI, examples and WebGPU previews.

To animate a surface, save these vertex and fragment expressions as `ripple.ff`. Run `target/release/ffgpu run ripple.ff --time 1 -o out/ripple.png`.

```ff
water = material(rgb8(42, 146, 239), rough=.24)
wave = .12 * sin(5*x + 2*z - time*2)
vertex = position + [0, wave, 0]
fragment = shaded + .18 * varying.x
draw(plane(3, 96), water, varying=.5 + 4*wave)
```

A three-component `vertex` is projected automatically. Four components specify clip coordinates. `varying` interpolates custom vertex data. `shaded` gives the built-in lighting result. A single `draw` can override either shader.

Package one or more scenes or models as a self-contained WebGPU page with `ffgpu view`. This command needs no Node.js installation.

Open `out/ffgpu-scene.html` in a binary distribution to explore six scenes, inspect color, depth and outlines, copy source and save PNGs. WebGPU enables camera controls and animation. Source users can generate the preview with `node scripts/scene_preview.mjs`. The [scene and filter example](examples/scene_filter.rs) renders 3D and draws 2D outlines in one command buffer. The [3D guide](docs/scene.md) covers syntax, resource bindings and performance.

## Generate and process PNGs

| [Procedural sunset](examples/sunset.ff) | [Glass sphere filter](examples/lens.ff) |
|---|---|
| ![Sunset](docs/sunset.png) | ![Glass sphere](docs/lens.png) |

```sh
target/release/ffgpu run examples/sunset.ff --size 1920x1080 --aa 4 -o out/sunset.png
target/release/ffgpu run examples/lens.ff -i out/sunset.png --aa 4 -o out/lens.png
target/release/ffgpu eval 'blur(gray(image))' -i out/sunset.png -o out/mono.png
target/release/ffgpu check examples/lens.ff --size 1920x1080
target/release/ffgpu compile examples/lens.ff --size 1920x1080 --aa 4 -o out/lens-demo
```

`-i` accepts up to two PNG, JPEG or WebP files. The output defaults to the first input size. Without assets, `u` and `v` are normalized coordinates increasing to the right and down. `rgb(u, v, 0.35)` draws a gradient. Output supports alpha.

The compiler emits a full-screen triangle vertex shader and a fragment shader for a single draw. `--verify` checks pixels against the CPU. `ffgpu run ... --bench 21` compares sampling options and times drawing. See [selection and timing](docs/rendering.md#automatic-tuning-and-timing).

Run `node scripts/preview.mjs` to create `out/ffgpu-render.html`. Drag the divider to compare five effects, read their source or save PNGs. The macOS distribution includes this page. Replacing the input image requires browser WebGPU.

## Tensor programs and five targets

[examples/linear.ff](examples/linear.ff) declares input sizes for offline compilation. Fixed shapes let the compiler select tiles, check alignment and remove some boundary tests.

```ff
x = input(256, 512)
w = input(512, 256)
b = input(256)
y = relu(x @ w + b)
```

```sh
target/release/ffgpu check examples/linear.ff
target/release/ffgpu compile examples/linear.ff -o out/linear
target/release/ffgpu run examples/linear.ff --demo --verify
target/release/ffgpu bench examples/linear.ff --samples 11 --cpp linear --out out/tuned
```

| Target | Output | Validation |
|---|---|---|
| `opengl` | GLSL 4.30 compute, 4.10 graphics | Graphics executed on macOS OpenGL 4.1. Compute checked with glslang |
| `vulkan` | SPIR-V 1.0 binary, `.spv` | Validated with spirv-val and executed via MoltenVK |
| `d3d` | HLSL 2018, `.hlsl`, optional `.dxil` | DXC generated DXIL. 3D HLSL also ran through SPIR-V. D3D12 driver checks are pending |
| `metal` | MSL 2.2, `.metal` | Native compilation, execution and reference checks |
| `webgpu` | WGSL, `.wgsl` | Naga validation, execution on Dawn and Chrome, tuning on Dawn |

A default export contains all five targets and one `manifest.json`. Compute entries include bindings, shapes, workgroup sizes, dispatch counts and Metal threadgroup storage. Picture entries specify the two shader stages, textures and draw parameters. Scenes add indexed meshes, uniforms, textures, camera, depth and blending. Select a subset with `-t vulkan,metal`. The host loads only the selected backend.

```sh
target/release/ffgpu compile examples/linear.ff -t d3d --dxc dxc -o out/d3d
target/release/ffgpu compile examples/linear.ff -t webgpu --variants -o out/web
```

`--dxc` takes a DXC executable path. `--variants` includes extra candidates in the manifest. Offline `compile` uses a static estimate. `bench --out` exports the compute schedule measured on this machine. The C++ header uses the chosen schedule. Measure again on a new device.

## How tensor optimization works

The compiler folds constants, removes dead operations, shares common expressions and reuses buffers with disjoint lifetimes. Elementwise work can fuse with matrix outputs or reduction inputs. Large global sums use hierarchical reductions.

Native execution defaults to `--tune auto`. On a cache miss small problems use static schedules and larger ones compare candidates. `bench` refreshes timings and checks stages against the CPU by default. The tuner measures individual stages, interleaves whole-graph trials of baseline, static and per-stage choices, then caches the fastest valid median. Results depend on available candidates, load, clocks and inputs.

On an Apple M4 Pro, the same whole-graph comparison measured a 512×512 f32 matrix product at **869.12 µs** for the baseline and **82.27 µs** for the winner. Both are FFGPU kernels. The static choice matched the winner for this size. In an independent retest the cached softmax schedule was slower than baseline. [Raw results and methodology](docs/performance.md) cover all eight tasks, variance and limitations.

## More examples

| Task | Programs |
|---|---|
| Load models and materials | [GLB](examples/vase.ff) · [glTF](examples/tiles.ff) · [OBJ and MTL](examples/boat.ff) |
| Lighting, depth and translucency | [studio.ff](examples/studio.ff) · [depth.ff](examples/depth.ff) · [transparency.ff](examples/transparency.ff) |
| Custom vertex and fragment shaders | [wave.ff](examples/wave.ff) · [paint.ff](examples/paint.ff) · [shaders.ff](examples/shaders.ff) |
| Read JSON input | [affine.ff](examples/affine.ff) · [affine.json](examples/affine.json) |
| Run literal arrays | [hello.ff](examples/hello.ff) · [predict.ff](examples/predict.ff) |
| Vector fusion and dot products | [map.ff](examples/map.ff) · [dot.ff](examples/dot.ff) |
| Matrix edge detection | [edges.ff](examples/edges.ff) |
| Procedural drawing | [gradient.ff](examples/gradient.ff) · [sunset.ff](examples/sunset.ff) |
| Image filters | [mono.ff](examples/mono.ff) · [poster.ff](examples/poster.ff) · [ink.ff](examples/ink.ff) |
| Sampling, masking and compositing | [lens.ff](examples/lens.ff) · [portrait.ff](examples/portrait.ff) · [layers.ff](examples/layers.ff) |
| Matrix products and activation | [gemm.ff](examples/gemm.ff) · [linear.ff](examples/linear.ff) |
| Row normalization | [normalize.ff](examples/normalize.ff) · [softmax.ff](examples/softmax.ff) |
| Single-head attention | [attention.ff](examples/attention.ff) |

## Scope and integration

Tensors are contiguous, row-major, static-shape `f32` with up to six axes and 128 MiB per tensor. `@` takes two matrices. Picture programs support 2D canvases, sampling, RGBA8 output and automatic vertex and fragment generation. Scenes support static meshes, metallic-roughness materials, lights, depth, blending and custom shaders. There is one UV set. Skeletal animation, automatic shadow maps, user thread barriers, dynamic shapes, mixed precision and automatic differentiation are unavailable.

- The [language reference](docs/language.md) covers syntax, shapes, fusion boundaries and numerics.
- [Direct calls](docs/integration.md) cover C, C++, Rust and JavaScript.
- [Generate native code](docs/native-code.md) or [load shaders separately](docs/backends.md) for five APIs.
- [Validation](docs/validation.md) covers offline, device and external toolchain checks.
