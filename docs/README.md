# FFGPU 0.3.2 documentation

**English** · [简体中文](README.zh.md) · [Website](https://jamyw7g.github.io/ffgpu/) · [Online manual](https://jamyw7g.github.io/ffgpu/docs.html#en/home) · [Language reference](language.md) · [Backend compatibility](compatibility.md)

Write tensor operations, image filters and 3D scenes in `.ff`. Run them directly or generate shaders and host code at build time for your own GPU pipeline.

The website, manual and repository open in English. Use the language link at the top of any page to switch to Simplified Chinese. Bookmark the [Chinese homepage](https://jamyw7g.github.io/ffgpu/zh.html) or the [Chinese manual](https://jamyw7g.github.io/ffgpu/docs.html#zh/home) to open it directly.

## Where to start

| Goal | Guide | What you can do |
|---|---|---|
| Write your first program | [Language reference](language.md) | Learn syntax, types, shapes, built-ins and diagnostics |
| Check a device or driver | [Backend compatibility](compatibility.md) | Distinguish runtime tests, compile-only checks and current limits |
| Get values or pixels | [Cross-platform API](integration.md) | Prepare and reuse jobs in C, C++, Rust or a browser |
| Use an existing GPU device | [Native code generation](native-code.md) | Use four C++17 headers or a WebGPU module |
| Load shaders yourself | [Backend integration](backends.md) | Build pipelines from a manifest, bind resources, synchronize and draw |

## Two ways to use one program

Start in the project or native binary bundle root. From source, run `cargo build --release --locked` first. Compiler-only builds provide `check` and `compile`. For the browser use the [WebAssembly SDK](integration.md#webgpu).

Open [affine.ff](../examples/affine.ff). The first line declares an input. The second yields the result.

```ff
x = input(5)
relu(x * 2 + 1)
```

**Run directly** to let the runtime select a device, prepare the pipeline and compute. The five numbers in [affine.json](../examples/affine.json) should produce `[0, 0, 1, 5, 11]`. In PowerShell put single quotes around `@examples/affine.json`.

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
```

**Compile for a native app** on a build machine without a GPU. The generated `manifest.json` records resource layouts and entry points. Use the headers or `program.mjs` directly. Select one platform with an option such as `-t metal`. For WebGPU alone, omit `--cpp affine`.

```sh
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

| Platform | Shader or binary | Host example |
|---|---|---|
| Metal | MSL | [Objective-C++](native-code.md#metal) |
| OpenGL | GLSL | [C++](native-code.md#opengl) |
| Vulkan | SPIR-V | [C++](native-code.md#vulkan) |
| D3D12 | HLSL, optional DXIL via DXC | [C++](native-code.md#d3d12) |
| WebGPU | WGSL | [JavaScript](native-code.md#webgpu) |

## Explore by task

- **Compute** · [Shapes and operators](language.md#tensor-operations) · [Matrix multiplication](../examples/linear.ff) · [Attention](../examples/attention.ff) · [Prediction](../examples/predict.ff)
- **Images** · [Coordinates, color and sampling](rendering.md) · [Gradient](../examples/gradient.ff) · [Glass sphere](../examples/lens.ff) · [Layers](../examples/layers.ff)
- **3D** · [Models, materials and lights](scene.md) · [Vertex and fragment shaders](scene.md#custom-vertex-and-fragment-shaders) · [Depth](../examples/depth.ff) · [Antialiasing](scene.md#dimensions-and-antialiasing)
- **Performance** · [Tuning and caching](performance.md) · [Comparison with handwritten Metal](backends.md#metal-kernel-measurements)
- **Validation** · [Example suite results](compatibility.md#example-suite-and-reproduction) · [Tests and reproduction](validation.md) · [Project overview](../README.md)

Run this command from the source tree to check code blocks across both languages, local links and five-target compilation of every complete `.ff` example.

```sh
python3 tests/documentation.py --cli target/release/ffgpu
```

Append `--device cpu` to run the snippets with the CPU reference implementation. With a full runtime build, use `--device metal`, `--device vulkan`, `--device opengl` or `--device d3d` to compare against CPU on the requested device. On macOS OpenGL, the test reports skipped compute examples separately.

## Language settings

English is the default for the website, manual and CLI. After building, run these commands from the project root. Use `--lang zh` for Simplified Chinese help and summaries or `--lang en` for English. The setting applies to one invocation and works with both the full CLI and the compiler-only build.

```sh
target/release/ffgpu --help
target/release/ffgpu --lang zh --help
target/release/ffgpu compile --lang zh --help
target/release/ffgpu --lang zh check examples/affine.ff
```

The `.ff` syntax, commands, options, JSON fields and generated native code stay the same. Compiler and driver diagnostics retain their original wording for troubleshooting. A 3D preview built with `ffgpu --lang zh view` opens in Chinese. Switch languages at the top of an image or 3D preview, or append `#zh` or `#en` to its URL.

In the repository, Markdown files without a language suffix are in English. The corresponding `.zh.md` files are in Simplified Chinese. Both editions share the same examples. Run `python3 tests/documentation.py` to check code blocks, section order and links.

## Reading offline

Open `index.html` in the docs bundle for offline access to both languages, figures and example sources. Press `/` to search. The language switch keeps your current section. External specifications require a network connection. Use a source or platform package to run examples.

To rebuild from the full source tree, use Python 3 and Cargo. The first build fetches the separately pinned Markdown renderer. Open `out/ffgpu-0.3.2-docs.html` for English or `out/ffgpu-0.3.2-docs.zh.html` for Simplified Chinese. Both include the language switch. The previous `.en.html` entry point still opens in English. `out/ffgpu-0.3.2-docs.zip` includes the bilingual reader and original Markdown files.

```sh
python3 scripts/build-docs
```

## Project website and publication checks

The [playground](https://jamyw7g.github.io/ffgpu/#playground) compiles for five targets inside the browser. Edit a compute, 2D or 3D sample. Run uses the local WebGPU device. Compile generates code for the selected backend. The ZIP includes the manifest, shaders and host files. When you switch languages in the same tab, the editor keeps your drafts, selected sample, backend and compiled files in memory. Copy edits you want to keep before reloading.

The website build requires Python 3, Rust, the WebAssembly target and the license files distributed with Rust. Testing downloads also requires Node.js 18 or later. Build both languages, the hosted reader and the browser compiler from one source tree.

```sh
rustup target add wasm32-unknown-unknown
python3 scripts/build-site
python3 tests/site.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory out/site
```

Open the [local website](http://127.0.0.1:8000/). GitHub Pages serves the root of `gh-pages`. Publish only the contents of `out/site/` to that branch, including the empty `.nojekyll` file. Keep source and build scripts on `main`. Rebuild and publish the site after source changes.

Use `python3 scripts/cargo-public build --locked --release` to remap local paths when distributing Rust binaries. The website build scans its output. Check the Git index before committing or scan a directory or ZIP directly. The checker covers common credentials, local identifiers, paths and PNG metadata. Review the files and commit email as well.

```sh
python3 scripts/check-privacy --staged
python3 scripts/check-privacy out/site
python3 tests/privacy.py
```
