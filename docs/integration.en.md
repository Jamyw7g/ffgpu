# Integrating FFGPU into an application

[Chinese](integration.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

Load a `.ff` file as a `Program`. Pass it to a `Runtime` for execution, or call `export` for your own renderer or compute framework. Both paths share the language, shape inference, model loading, optimization, sizing and antialiasing rules. You can use either path independently.

| Task | C++17 | Rust |
|---|---|---|
| Load a file | `ffgpu::Program::load(path)` | `Program::load(path)?` |
| Compile a string | `ffgpu::Program::compile(source)` | `Program::compile(source)?` |
| Run once | `gpu.run(p, inputs)` | `gpu.run(&p, inputs)?` |
| Prepare for repeated use | `auto job = gpu.prepare(p, inputs)` | `let mut job = gpu.prepare(&p, inputs)?` |
| Export offline | `p.export_to("metal,vulkan", dir)` | `p.export(dir, &[Target::Metal, Target::Vulkan])?` |
| Generate native calls | `p.export_cpp("affine", "all", dir)` | `Export::new(&Target::ALL).with_cpp("affine").write(&p, dir)?` |

A `Program` is independent of the device. A build machine can compile and export all five targets without opening a GPU. `Runtime` owns the device. A `Job` or `Executable` retains the pipelines, GPU buffers and dispatch plan. Usually, you create a single runtime, prepare each program once and reuse jobs across frames. Call `run` to read back values or pixels. To insert resources into an existing graphics pipeline, use [generated host code](native-code.en.md), [native shaders with a manifest](backends.en.md) or the [Rust texture API](scene.en.md#feeding-3d-output-directly-into-a-2d-filter).

## Inputs and outputs

- Compute programs take named, contiguous, row-major `f32` tensors. For offline builds, declare shapes in the file with `x = input(5)`. Inline expressions can also infer shapes from input data. A scalar is a rank-zero tensor. The result contains its shape and a flat array of values.
- An image program takes up to two RGBA8 images and returns top-down RGBA8 pixels. Direct execution with an image uses the first input's size by default. For offline builds, set `--size` to fix the output dimensions and supply inputs from the host. The default size with no other information is 1280×720.
- `draw(...)` identifies a scene. The compiler resolves model and texture paths relative to the source file. The result contains RGBA8 color and `width * height` depth samples of type `f32`. `set_time` and `set_camera` reuse geometry and pipelines.
- Detection uses syntax tokens and ignores keywords in filenames. `x` and `y` denote pixel coordinates when no matching tensor is declared or supplied. An ambiguous expression such as `0.5` defaults to a scalar. Select `--kind render` or supply dimensions for a solid gray image. In C++ use `{640, 360, 1, "render"}`. In Rust use `Compiler.kind`. See [antialiasing](scene.en.md#dimensions-and-antialiasing) for the sampling rules.
- Keep shapes, image count and input dimensions fixed when updating data. Prepare a new job if they change. The default `auto` can fall back to CPU only if device initialization fails. An explicit device request returns an error on failure.

## Command line

```sh
cargo build --release --locked
target/release/ffgpu info
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu run examples/gradient.ff --size 640x360 -o out/gradient.png
target/release/ffgpu eval 'gray(image)' -i out/gradient.png -o out/gray.png
target/release/ffgpu run examples/ball.ff --size 640x360 --aa 4 -o out/ball.png
target/release/ffgpu compile examples/ball.ff --size 640x360 --aa 4 -t all --cpp ball -o out/gen/ball
target/release/ffgpu check examples/attention.ff --json
target/release/ffgpu bench examples/linear.ff --json --samples 11
```

`run` reads a file and `eval` reads a string. Supply tensors with `--data '{"x":[1,2]}'` or `--data @input.json`. `--demo` generates deterministic inputs. `--full` prints every value, with a default limit of 16 otherwise. Use `-o` to write a PNG. Device and tuning messages go to standard error. Results go to standard output.

`--device gpu` requires a GPU and `--device cpu` selects the reference implementation. `--verify` and `bench` require a GPU. macOS defaults to Metal. For Vulkan on macOS, configure the Vulkan Loader and MoltenVK, then build with `--features moltenvk`. The binary bundle provides `scripts/ffgpu-vulkan run`. `--device` selects a runtime device, while `-t` selects compiler targets. JavaScript creates the WebGPU device. Set `--cache DIR` to choose the native tuning cache directory or `--no-cache` to disable reads and writes. `bench --out DIR -t metal --cpp linear` exports a Metal header using the measured compute plan. `--cpp` requires at least one native C++ target. Use `-t webgpu` for a WebGPU-only export.

## C and C++

`cargo build --release --locked` builds the shared library and CLI. C++ clients need [ffgpu.hpp](../include/ffgpu.hpp) and [ffgpu.h](../include/ffgpu.h). Run the [complete example](../examples/direct.cpp) to try compute, 3D rendering, filtering and offline compilation in one process.

```sh
clang++ -std=c++17 -Iinclude examples/direct.cpp -Ltarget/release -lffgpu -Wl,-rpath,"$PWD/target/release" -o target/direct
target/direct auto all
target/direct cpu
```

On macOS you can link with `-Wl,-rpath,@executable_path/release` to make the directory movable. On Windows, link the import library from a Visual Studio developer shell and place `ffgpu.dll` beside the application.

```bat
cl /std:c++17 /EHsc /Iinclude examples\direct.cpp target\release\ffgpu.lib /Fe:target\release\direct.exe
target\release\direct.exe auto all
```

You can pass an expression in a single call. `eval` takes source and `run` takes a compiled `Program`. All three results below stay in memory.

```cpp
ffgpu::Runtime gpu;
auto y = gpu.eval("relu(x * 2 + 1)", {}, {{"x", {-1, 2, 5}}});
auto pixels = gpu.eval("rgb(u, v, 0.35)", {640, 360});
auto frame = gpu.eval("draw(sphere())", {640, 360});
```

The two fields in `{"x", {1, 2, 3, 4}}` describe a vector of length 4. The three fields in `{"x", {2, 2}, {1, 2, 3, 4}}` interpret the same data as a 2×2 matrix. To specify only a shape, pass `{"x", {2, 2}, {}}` and supply values at execution time.

This example runs a shape-specialized operator twice. You can also pass `program` to another runtime. `export_to` accepts a comma-separated target list or `"all"`.

```cpp
ffgpu::Inputs inputs{{"x", {3}, {-1, 2, 5}}};
auto program = ffgpu::Program::compile("relu(x * 2 + 1)", {}, inputs);
ffgpu::Runtime gpu;
auto job = gpu.prepare(program, inputs);
auto a = job.run();
job.write("x", {2, 3, 4});
auto b = job.run();
program.export_to("metal,vulkan", "out/op");
```

Process pixels in memory by passing tightly packed RGBA8 bytes. Release the input memory once `prepare_source` returns. Call `upload` for the next frame.

```cpp
std::vector<uint8_t> pixels(640 * 360 * 4, 255);
FFImage input{640, 360, pixels.data(), pixels.size()};
auto filter = gpu.prepare_source("gray(image)", {}, ffgpu::Inputs::pictures({input}));
auto image = filter.run();
pixels[0] = 0;
filter.upload({input});
auto updated = filter.run();
```

The `Result` returned by `job.run()` owns its memory. Further calls preserve previous results. The pointers `a->values`, `image->rgba` and `frame->depth` and the view from `image.image()` expire with their owning result. C++ throws exceptions. C returns a null pointer or `-1`. Read `ffgpu_error()` immediately on the calling thread after failure. Use each job serially on the thread that created it.

The C flows are `ffgpu_compile → ffgpu_prepare → ffgpu_job_run` and `ffgpu_compile → ffgpu_export`. Zero-initialize `FFSource` and set exactly one of `file` and `source`. Create a runtime with `ffgpu_runtime_create("auto")` and provide tensors or images at preparation time. The job retains the execution resources, so you can release the module and runtime after preparation. Release each returned `FFResult` separately, then release the job. See [ffgpu.h](../include/ffgpu.h) for signatures.

### Continuous rendering and postprocessing

`filter` accepts a single-input image expression and keeps the current output size. `then` accepts a compiled single-input image program and can resize the output. You can append multiple passes. Camera, time and input updates still apply to the original job. `run` returns the final image. To read depth, call `run` on the scene before attaching a filter. On GPU, each intermediate color texture feeds the next draw directly.

```cpp
auto scene = gpu.load("examples/ball.ff", {1280, 720, 4});
auto ink = ffgpu::Program::load("examples/ink.ff", {640, 360});
scene.filter("gray(image)").then(ink);
scene.set_camera({1, 1, 3}, {0, 0, 0});
auto result = scene.run(); // 640 x 360 RGBA8
```

### Using only the compiler in build tools

[compile.cpp](../examples/compile.cpp) retrieves the manifest and shader bytes in memory. `package.text("manifest.json")` returns a UTF-8 view. Pass the manifest's `file` field to `package.file(name)` to read `data` and `size`, including binary SPIR-V. The data stays valid until the package is destroyed. `program.export_to` writes the same resources to disk and can also invoke DXC.

```cpp
auto program = ffgpu::Program::load("examples/affine.ff");
auto package = program.emit_cpp("affine", "metal,vulkan");
const FFFile header = package.file("affine.metal.hpp");
std::cout << header.size << " bytes of Objective-C++\n";
std::cout << package.text("manifest.json") << "\n";
for (size_t i = 0; i < package.size(); ++i) {
    const FFFile file = package[i];
    std::cout << file.name << " " << file.size << "\n";
}
```

Existing native pipelines can obtain shaders directly with `program.emit("metal,vulkan")`. Use `program.export_cpp("affine", "all", "out/gen/affine", false, "dxc")` to write C++ headers and DXIL together. C offers `ffgpu_emit_cpp` and `ffgpu_export_cpp`. See [native code](native-code.en.md) for header usage.

The standard shared library provides the full API. A build machine can build only the compiler and CLI without linking wgpu or installing a GPU driver. The separate `ffgpu` executable below provides `check` and `compile`. Its shared library exports ten compiler and package functions. Define `FFGPU_COMPILER_ONLY` to hide runtime declarations.

```sh
cargo build --release --locked --lib --bin ffgpu --no-default-features --target-dir target/compiler
target/compiler/release/ffgpu compile examples/ball.ff -t metal,opengl --cpp ball -o out/ball-only
clang++ -std=c++17 -DFFGPU_COMPILER_ONLY -Iinclude examples/compile.cpp -Ltarget/compiler/release -lffgpu -Wl,-rpath,"$PWD/target/compiler/release" -o target/compile-only
target/compile-only examples/affine.ff metal,vulkan
target/compile-only examples/ball.ff all out/ball-package ball
```


## Rust

Use `gpu.eval("relu(x*2+1)", Inputs::vector("x", [-1., 2., 5.]))?` for one call. For an undeclared vector, `eval` and `load` infer length from the number of elements. Declare higher ranks with `x = input(2, 2)` in the source or set `Compiler.shapes`.

Run `cargo run --release --example direct` for the [complete example](../examples/direct.rs). Other Rust projects can add this repository as a local Cargo path dependency. The example below runs compute and rendering on one runtime and exports the same compute program to Metal and Vulkan.

```rust
use ffgpu::{Export, Inputs, Program, Runtime, Target, parse_data};

fn main() -> anyhow::Result<()> {
    let op = Program::load("examples/affine.ff")?;
    let (_, data) = parse_data(r#"{"x":[-3,-1,0,2,5]}"#)?;
    let gpu = Runtime::new()?;
    let mut job = gpu.prepare(&op, Inputs::Tensors(data))?;
    assert_eq!(job.run()?.values()?, &[0., 0., 1., 5., 11.]);
    job.write("x", &[1., 2., 3., 4., 5.])?;
    assert_eq!(job.run()?.values()?, &[3., 5., 7., 9., 11.]);
    let mut scene = gpu.load("examples/ball.ff", Inputs::None)?;
    scene.run()?.save_png("ball.png")?;
    let target = [Target::Metal, Target::Vulkan];
    let export = Export::new(&target).with_cpp("affine");
    let package = export.emit(&op)?;
    assert!(package.files.contains_key("affine.metal.hpp"));
    export.write(&op, "out/op")?;
    Ok(())
}
```

Use `Compiler { size: Some([640, 360]), ..Default::default() }.load(path)?` to set the size. `compiler.compile_with_assets(source, &files)?` reads models and textures from an in-memory `AssetMap`. `op.emit(&Target::ALL)?` returns an in-memory package containing `manifest` and `files`. Append a pass with `job.filter("gray(image)")?`. `job.benchmark(21)?` times all GPU draws and filters. Check `job.reports()` for tuning results. For manual submission or GPU timing, use the lower-level [Session](../examples/session.rs), [RenderSession](rendering.en.md#rust) and [SceneSession](scene.en.md#rust) APIs. The C types `FFProgram`, `FFRenderer` and `FFScene` remain available for compatibility.

## WebGPU

### Running source in a browser

`Runtime.create()` loads the WebAssembly compiler in the browser and requests a WebGPU device. You can pass an existing `device`. In that case the caller retains responsibility for freeing it after `destroy()`. The same `.ff` language handles compute, images and scenes. WebAssembly uses the same Rust compiler described above. Compilation is independent of WebGPU. Execution requires a WebGPU-capable browser in a secure context.

The binary distribution includes `out/browser/`. For a source build, use the commands below. Deploy `ffgpu.wasm` and all four ES modules together.

```sh
rustup target add wasm32-unknown-unknown
scripts/build-browser
python3 -m http.server 8000 --bind 127.0.0.1
```

After starting a server in the repository root, run `await import("/examples/direct.mjs")` in the developer console at `http://127.0.0.1:8000/`. The [complete example](../examples/direct.mjs) prints compilation results, tensors and pixels. An application can use its own ES module as follows.

```js
import {Runtime} from "./out/browser/ffgpu.mjs";
const gpu = await Runtime.create();
try {
  const y = await gpu.run("relu([-3,-1,0,2,5] * 2 + 1)");
  console.log([...y]); // [0, 0, 1, 5, 11]

  const pixels = await gpu.run("rgb(u,v,.35)", {}, {size:[640,360]});
  console.log(pixels.length); // 921600

  const scene = await gpu.load("./examples/ball.ff", {size:[640,360], aa:4});
  try {
    const frame = await scene.run();
    console.log(frame.depth[180*640+320]);
    const gray = await gpu.run("gray(image)", {image:scene.draw()});
    console.log(gray.length);
  } finally { scene.destroy(); }
} finally { gpu.destroy(); }
```

For one call, use `await gpu.run("relu(x*2+1)", {x: new Float32Array([-1,2,5])})`. Arrays default to vectors. An explicit `input(...)` or `shapes` overrides this inference. For repeated execution keep a job from `await gpu.prepare(source, options)` or `await gpu.load(url, options)`. `op.run({x:new Float32Array(...)})` accepts named tensors. `picture.run({image})` accepts `{width,height,data}` or a sampleable RGBA8 texture. `draw()` returns a GPU texture, so `filter.draw({image:scene.draw()})` avoids intermediate CPU readback. Call `job.destroy()` when finished. The high-level API automatically generates variants for compute and scenes. Set `variants:false` for the static plan.

Pass `assets` when loading a scene with external resources. Keys match relative paths in the source. Include MTL, texture and binary dependencies in the same map. The compiler reads only the assets that the caller supplies.

```js
const data = await (await fetch("./examples/models/vase.glb")).arrayBuffer();
const vase = await gpu.load("./examples/vase.ff", {
  size:[640,360], assets:{"models/vase.glb":data}
});
try { console.log((await vase.run()).width); }
finally { vase.destroy(); }
```

### Browser compiler only

This example runs without creating a GPU device. `files` is a `Map<string,Uint8Array>` you can pass to an asset system or save to a distribution directory. Targets can be a string, an array or `"all"`. D3D export from WebAssembly emits HLSL. Use native DXC separately to compile DXIL. Compilation is synchronous, so consider using a Worker for large scenes.

```js
import {Compiler} from "./out/browser/ffgpu.mjs";
const compiler = await Compiler.create();
const program = compiler.compile("relu(x * 2 + 1)", {
  shapes:{x:[5]}, target:["metal","vulkan","webgpu"], cpp:"affine"
});
const header = program.manifest.cpp.headers.metal;
console.log(header, program.files.get(header).byteLength);
const stage = program.manifest.stages[0];
const msl = stage.shaders.find(s => s.target === "metal");
console.log(msl.entry, new TextDecoder().decode(program.files.get(msl.file)));
```

If the package includes WebGPU, `await gpu.prepare(program)` accepts the compiled program above. In Node.js you can inject a local file reader with `Compiler.create({readBytes:readFile})`. When using `Runtime.create({compiler, device})`, the host provides the WebGPU objects and constants. See the [test](../tests/browser.mjs).

### Deploying a precompiled WebGPU package


WebGPU export includes `program.mjs`. Deploy the entire directory with the app and serve it in a secure context. The browser uses the generated module and compiled resources directly. This deployment has no dependency on Rust, the FFGPU shared library or the repository's `runtime/` directory. The following commands share `out/web-only` with the example code. The binary bundle also ships three programs under `out/direct` that you can use immediately.

```sh
target/release/ffgpu compile examples/affine.ff -t webgpu -o out/web-only/affine
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t webgpu -o out/web-only/gradient
target/release/ffgpu compile examples/ball.ff --size 640x360 -t webgpu -o out/web-only/ball
```

```js
import {load as makeOp} from "./out/web-only/affine/program.mjs";
import {load as makePicture} from "./out/web-only/gradient/program.mjs";
import {load as makeScene} from "./out/web-only/ball/program.mjs";

const adapter = await navigator.gpu.requestAdapter();
if (!adapter) throw new Error("A WebGPU adapter is required");
const device = await adapter.requestDevice();
const op = await makeOp(device);
const picture = await makePicture(device);
const scene = await makeScene(device);
try {
  const y = await op.run({x: new Float32Array([-3, -1, 0, 2, 5])});
  const rgba = await picture.run();
  const frame = await scene.run();
  console.log(y, rgba.length, frame.depth[180 * 640 + 320]);
} finally {
  scene.destroy();
  picture.destroy();
  op.destroy();
  device.destroy();
}
```

The default reader uses `fetch`. You can inject `load(device, url => readFile(url))`. See the [headless test](../tests/modules.mjs). `--variants` exports compute and scene candidates for device selection. Image programs use one fused fragment shader. Driver changes and device load affect tuning, so the selected plan has no global optimality guarantee.

## Loading resources in native APIs

See [2D vertices, fragments and textures](rendering.en.md#compiling-to-five-targets) and [3D meshes, materials, depth and antialiasing](scene.en.md#compiling-to-five-backends) for graphics packages. This section covers compute resources. See [examples/native](../examples/native) for complete native loaders.


`slot_bytes` in `manifest.json` gives the capacity of each physical slot. Populate slots from `inputs`. `name` identifies an external input and `values` contains a source array literal. Execute `stages` in order. Each entry in `bindings` specifies the `slot`, `binding`, `bytes` and access mode. Stages may reuse slots. Custom hosts must make earlier writes visible to later reads and wait for execution before readback.

`dispatch` gives the workgroup count in three dimensions. `workgroup` gives the thread count per workgroup. `shaders` lists filenames and potentially escaped entry points by `target`. Each alternative uses the same inputs and output as the default plan and has its own grid, workgroup and shader. An identity program that needs no computation can point directly to an input slot and have an empty stage list.

| Target | Binding and execution rules |
|---|---|
| OpenGL | Compute shaders require 4.3. Use `binding` as the SSBO binding point. Insert a storage buffer memory barrier between dependent dispatches. |
| Vulkan | Use storage buffers in descriptor set 0. The device needs the StorageBuffer storage class. Vulkan 1.1 or newer is recommended. |
| D3D12 | Use raw buffers in space 0. Bind inputs at `tN` and outputs at `uN`, where N is `binding`. Use DXC flags `-T cs_6_0 -HV 2018 -E ENTRY -O3`. When present, `binary` points to compiled DXIL. |
| Metal | Use `binding` as the `setBuffer` index. Call `setThreadgroupMemoryLength` for each index in `metal_threadgroup_bytes` order. Read the actual entry point from `shaders`. |
| WebGPU | Use bind group 0 with `read-only-storage` for inputs and `storage` for outputs. Automatic pipeline layouts are supported. |

Load trusted sources and packages only. The runtime provides no sandbox for untrusted GPU programs.
