# FFGPU 0.3.2 backend compatibility

[Chinese](compatibility.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md)

**All five targets accept compute, picture and 3D programs.** Execution also depends on the device and driver. Use Metal first on Apple silicon, or MoltenVK for an existing Vulkan application. Validate D3D12 on Windows and any other hardware you intend to ship on.

This table separates three choices. `compile -t` selects an output format. `run --device` selects the native runtime device. JavaScript creates a `GPUDevice` for browser execution. A build machine can target other platforms from the same `.ff` file.

## Execution coverage

These results come from an Apple M4 Pro. **Tested** means both a direct call and a separately loaded export ran and were compared against reference results. **Offline** means compilation, linking or artifact checks only. Test results apply to the configurations listed.

| Backend | Compute | 2D pictures | 3D and depth | Verification environment |
|---|---|---|---|---|
| Metal | Tested | Tested | Tested | macOS, native runtime and standalone Objective-C++ host |
| Vulkan | Tested | Tested | Tested | macOS, Vulkan Loader and MoltenVK. Native Linux and Windows drivers remain untested |
| OpenGL | 4.3 offline | 4.1 tested | 4.1 tested | macOS CGL. Explicit compute requests on this driver return an error |
| D3D12 | Offline | Offline | Offline | DXC, DXIL and Windows x64 cross-linking checked. Hardware and WARP still need testing |
| WebGPU | Tested | Tested | Tested | Node.js with Dawn and headless Chrome 159 on macOS, direct calls and standalone modules |

**How to interpret the results**

- The 29 [`.ff` examples](../examples/) comprise 11 compute programs, 8 pictures and 10 scenes. All exported to five targets. All 116 C++ headers compiled, and 29 `program.mjs` files passed syntax checks. Separate host tests compared 11 compute, 20 picture and 14 scene fixtures against references, subject to the platform coverage above.
- [Native equivalence tests](../tests/native.rs) execute a `Program` and then export it for a separate process. They compare tensor shapes and values, image channels, scene color and floating-point depth. [WebGPU equivalence tests](../tests/browser.mjs) cover the JavaScript path.
- The generated-header applications also ran compute on Metal and Vulkan, and pictures and scenes on Metal and OpenGL. Vulkan graphics ran through the manifest loader. Some HLSL graphics fixtures ran on Vulkan after translation to SPIR-V. Those runs do not establish D3D12 driver support.

## Outputs and host requirements

| Target | Direct call | Offline output | Existing application |
|---|---|---|---|
| `metal` | `--device metal` | [MSL 2.2](https://developer.apple.com/documentation/metal/mtllanguageversion/version2_2), `.metal` | Include `NAME.metal.hpp` in [Objective-C++](../examples/compiled/metal.mm), create pipelines and encode into an existing command buffer |
| `vulkan` | `--device vulkan` | [SPIR-V](https://docs.vulkan.org/guide/latest/what_is_spirv.html) 1.0, `.spv` | The [example](../examples/compiled/vulkan.cpp) uses Vulkan 1.1 and Vulkan-Hpp. `NAME.vulkan.hpp` only requires the Vulkan C headers |
| `opengl` | `--device opengl` | Desktop GLSL 4.10 graphics `.vert`, `.frag` and 4.30 compute `.comp` | Include the GL loader before `NAME.opengl.hpp`. The host supplies the context and framebuffer. [Pictures](../examples/compiled/opengl.cpp) · [Scenes](../examples/compiled/scene_gl.mm) |
| `d3d` | `--device d3d` | HLSL 2018, [Shader Model 6.0](https://learn.microsoft.com/en-us/windows/win32/direct3dhlsl/hlsl-shader-model-6-0-features-for-direct3d-12), optional `.dxil` | The [D3D12 example](../examples/compiled/d3d12.cpp) requires DXIL in `NAME.d3d.hpp`. Export with `--dxc dxc` |
| `webgpu` | JavaScript `Runtime.create()` | WGSL, `.wgsl` and `program.mjs` | [`load(device)`](../tests/modules.mjs) accepts an existing device. Browsers require WebGPU and a [secure context](https://developer.mozilla.org/en-US/docs/Web/API/WebGPU_API) |

The [shader generator](../src/backend.rs) sets the output versions. The [native runtime](../src/runtime.rs) generally uses wgpu. Explicit OpenGL on macOS uses CGL. The runtime, compiler and sample host have different requirements. `SPIR-V 1.0` describes the file format. `Vulkan 1.1` is the API version requested by the example.

### Platform notes

- **Apple silicon** provides [OpenGL up to 4.1](https://developer.apple.com/videos/play/wwdc2020/10631/?time=1555). FFGPU compute uses [`glDispatchCompute`](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glDispatchCompute.xml) and GLSL 4.30. You can export these files on a Mac and run the computation locally on Metal or Vulkan. The desktop shaders do not target WebGL, OpenGL ES or a legacy profile.
- **Windows** targets Direct3D 12. A native filesystem export can invoke [DXC](https://github.com/microsoft/DirectXShaderCompiler) to produce DXIL. In-memory and WebAssembly exports emit HLSL. The Windows device must support the selected shaders and resource formats.
- **WebGPU** source compilation in the browser uses the WebAssembly SDK. A precompiled `program.mjs` needs only the module, manifest, WGSL and assets. The JavaScript compiler defaults to `webgpu`. Pass `{target:"all"}` to emit five targets. The native CLI has no `--device webgpu`.
- **Other systems** can build and try the wgpu backends available there. Linux, mobile hardware, discrete GPUs, virtual machines and individual browsers need their own validation. Run the checks below on your deployment device.

## What carries across targets

| Program | Shared across all targets | Host responsibilities |
|---|---|---|
| [Compute](language.en.md) | Static `f32` shapes, broadcasting, matrix products, reductions, softmax, staging and memory reuse | Size buffers from the slots, supply inputs and literals, handle synchronization around the submission |
| [Pictures](rendering.en.md) | Full-screen triangle, per-pixel expressions, up to two input images, straight-alpha RGBA8 output | Upload input textures, allocate color at the compiled size and preserve the top-left origin |
| [Scenes](scene.en.md) | Static meshes, materials, lights, vertex and fragment expressions, blending, depth and antialiasing | Upload meshes and uniforms, draw in order and set depth and blend state. Supersampling adds a resolve pass |

Direct calls take care of the host work in this table. With offline export, `--cpp NAME` generates C++17 bindings and command encoders. The application still owns its device, queue and resource lifetimes. Omit `--cpp` for a WebGPU-only export. Follow the viewport and readback conventions in the [backend examples](backends.en.md) to avoid an extra Y flip.

### Limits and performance

- Tensors have at most six axes and 33,554,432 `f32` values per tensor, or 128 MiB. Dynamic shapes, mixed precision and arbitrary thread synchronization are unavailable. Matrix products take rank-two inputs.
- The per-axis cap is `min(16384, device_limit)`. Pictures sample within the fragment shader. Scenes supersample by multiplying both internal dimensions by `sqrt(samples_per_pixel)`. At a device limit of 16,384, output axes can reach 16,384, 8,192 and 4,096 at 1, 4 and 16 samples. Memory, readback limits and concurrent attachments can reduce those sizes.
- The default canvas is 1280×720. Pictures can inherit the first input size. Pictures default to one sample. Scenes default to four if neither axis exceeds 4,096 and the area is at most 8,388,608 pixels, otherwise one. When supplying your own WebGPU device, check [`device.limits`](https://www.w3.org/TR/webgpu/#limits).
- Offline compilation uses a static choice. `bench --out` exports the compute schedule selected by measurements on this device and shape. `--variants` retains extra candidates for compute or scenes. Generated C++ uses the primary choice. Measure again after changing hardware, backend or driver. See [tuning policy](performance.en.md).
- Math functions, accumulation order, triangle edges and blending can vary across devices. Use the [numeric and pixel tolerances](validation.en.md) when comparing backends. Byte equality across devices is too strict.

## Check your own device

Run from the project root. For a source checkout, start with `cargo build --release --locked`. The first group emits all five targets on a build machine without a GPU. The second group uses Metal and requires a GPU and CPU reference checks.

```sh
target/release/ffgpu check examples/affine.ff --json
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/check/affine
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t all --cpp gradient -o out/check/gradient
target/release/ffgpu compile examples/ball.ff --size 640x360 --aa 4 -t all --cpp ball -o out/check/ball
```

```sh
target/release/ffgpu info --backend metal
target/release/ffgpu run examples/affine.ff --data @examples/affine.json --device metal --verify
target/release/ffgpu run examples/gradient.ff --size 640x360 --device metal --verify -o out/check/gradient.png
target/release/ffgpu run examples/ball.ff --size 640x360 --aa 4 --device metal --verify -o out/check/ball.png --depth-raw out/check/ball.f32
```

Expect `[0, 0, 1, 5, 11]`, two 640×360 PNGs and a 921,600-byte depth file. Check the device name and verification result. `auto` may fall back to CPU on device initialization failure. `gpu` requires a GPU.

| Target | How to run the check |
|---|---|
| macOS OpenGL | Replace `metal` with `opengl` in the graphics commands. Skip compute |
| macOS Vulkan | In the binary package use `scripts/ffgpu-vulkan info` and `scripts/ffgpu-vulkan run examples/affine.ff --data @examples/affine.json --verify`. Source builds require `--features moltenvk` and a working loader and driver |
| Windows D3D12 | Run `scripts\check-d3d12.cmd` from the Windows x64 package, then `scripts\check-d3d12.cmd --warp` for software tests. Record results separately |
| WebGPU | Follow [browser execution and offline compilation](integration.en.md#webgpu). With Node.js and Dawn run `node tests/browser.mjs` and `node tests/modules.mjs` |

## Example suite and reproduction

See separate records for [native direct calls](compatibility-m4-pro.json), [standalone export consumers](compatibility-exported.json) and [both browser paths](compatibility-chrome.json). Count each top-level source in `examples/` once. Except for the compiler row, a pass requires both direct execution and loading an exported program to pass CPU comparisons. Compute uses fixed-seed `--demo` inputs. Graphics run at 321×197 with four samples per pixel for 3D.

| Path | Compute | Pictures | 3D | Checks |
|---|---:|---:|---:|---|
| Compiler only | 11/11 | 8/8 | 10/10 | Five output targets, manifests and native headers |
| Metal | 11/11 | 8/8 | 10/10 | `--verify` and standalone host vs CPU |
| Vulkan / MoltenVK | 11/11 | 8/8 | 10/10 | `--verify` and standalone host vs CPU |
| OpenGL 4.1 | 11 skipped | 8/8 | 10/10 | `--verify` and standalone host, graphics only on this system |
| Chrome 159 / WebGPU | 11/11 | 8/8 | 10/10 | Direct WebAssembly compilation and standalone `program.mjs`, each vs CPU |
| D3D12 | Pending | Pending | Pending | No Windows device run |

The [native test script](../tests/compatibility.py) requires Python 3 and a local `ffgpu`. By default it only checks exports. The second command targets macOS Metal and system OpenGL. Use `--device d3d` on Windows or `--device vulkan` with a configured Vulkan driver. The script prints JSON and exits with a nonzero code on failure.

```sh
python3 tests/compatibility.py --cli target/compiler/release/ffgpu
python3 tests/compatibility.py --device metal --device opengl
```

The [browser checks](../tests/browser-smoke.mjs) use `out/browser/` and `out/direct/` from the browser distribution. Run `python3 -m http.server 8000 --bind 127.0.0.1` in the extracted root, visit `http://127.0.0.1:8000/` in a WebGPU browser and run this in the developer console.

```js
const {checkWebGPU, checkExamples} = await import("./tests/browser-smoke.mjs");
console.log(await checkWebGPU());
console.log(await checkExamples());
```

The first check compares both paths for `affine`, `gradient` and `ball`. The run returned `[0,0,1,5,11]`, 921,600 image bytes and a center depth of approximately 0.987536. The second compiles and runs 29 examples in the browser and checks output invariants. Both checks run without generating CPU reference files.

### Checking both paths against CPU references

Run the [reference generator](../tests/example_exports.rs) from the source tree, browser bundle or full native package. It uses a separate build directory and writes five targets, inputs and CPU results under `target/example-exports/`. Building requires Rust and Cargo. Reference generation works without a GPU.

```sh
cargo test --locked --release --no-default-features --target-dir target/compiler --test example_exports -- --ignored --nocapture
```

With the local server above and the SDK in the browser bundle, run the following in the console. This runs the browser-compiled program and the offline module on the same device and compares each against the same CPU output. For a source build, first build the browser SDK using the [integration guide](integration.en.md#webgpu).

```js
console.log(await (await import("./tests/browser-smoke.mjs")).checkExamples({compare:true}));
```

The following macOS command also tests standalone native hosts. It requires `target/ffgpu-native`. Build the host with `scripts/build-native --vulkan`. For Metal and OpenGL alone run `scripts/build-native` and drop `vulkan` from the list. See [Vulkan setup](backends.en.md#vulkan). Results go to `target/example-exports/index.json`.

```sh
FFGPU_EXAMPLE_HOSTS=metal,vulkan,opengl cargo test --locked --release --no-default-features --target-dir target/compiler --test example_exports -- --ignored --nocapture
```

With these deterministic inputs, the independent native hosts and Chrome both had a maximum tensor absolute error of about `3.43323e-5` and a maximum image channel difference of 1/255. Each 3D scene contained 63,237 pixels. No frame had more than four color outliers or two depth outliers. All passed the [error criteria](validation.en.md#error-criteria). These results cover the listed resolutions, inputs and devices only.

[Language reference](language.en.md) · [Direct calls](integration.en.md) · [Native call sites](native-code.en.md) · [Validation details](validation.en.md)
