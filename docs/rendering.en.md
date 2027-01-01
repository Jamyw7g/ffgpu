# Image rendering

[Chinese](rendering.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

The [native image examples](backends.en.md#image-programs) render a sunset with Metal, apply a glass sphere with OpenGL and reuse textures in WebGPU.

For postprocessing 3D scenes, see [passing a texture directly to a filter](scene.en.md#feeding-3d-output-directly-into-a-2d-filter). Both passes can share one device.

An image program computes the color of the current pixel. FFGPU evaluates the same expression for every pixel and uses the last line as the result. `image` is the input color at the current position. `u` increases to the right and `v` downwards.

| Procedural [mountain sunset](../examples/sunset.ff) | [Glass sphere](../examples/lens.ff) applied to the image on the left |
|---|---|
| ![Mountain lake at sunset](sunset.png) | ![Refraction through a glass sphere](lens.png) |

## Your first image

Run these commands from the project root. From source, first run `cargo build --release --locked`. The macOS binary package includes the executable. You can open `out/ffgpu-render.html` directly.

```sh
F=target/release/ffgpu

# Draw a gradient without any assets.
$F eval 'rgb(u, v, 0.35)' --size 800x480 -o out/gradient.png

# Render the landscape and use it as input for the glass sphere.
$F run examples/sunset.ff --size 1920x1080 --aa 4 -o out/sunset.png
$F run examples/lens.ff -i out/sunset.png --aa 4 -o out/lens.png

# Keep the original size for grayscale, blur and circular cropping.
$F eval 'gray(image)' -i out/sunset.png -o out/mono.png
$F eval 'blur(gray(image))' -i out/sunset.png -o out/blur.png
$F run examples/portrait.ff -i out/sunset.png -o out/cut.png

# Bind inputs to image and image2 in order.
$F run examples/poster.ff -i out/sunset.png -o out/poster.png
$F run examples/layers.ff -i out/sunset.png -i out/poster.png -o out/layers.png

# Return the input color at the new size.
$F eval 'image' -i out/sunset.png --size 640x360 -o out/small.png
```

`eval` takes an expression and `run` takes a source file. `-i` is short for `--input`. `-o` selects the output PNG, defaulting to `render.png`. Replace the `-i` paths with your own PNG, JPEG or WebP images. The decoder applies orientation metadata for still images. Output omits source metadata such as EXIF. The CLI rejects overwriting an input path.

Width and height each range from 1 to 16,384 pixels, subject to device texture limits, memory and VRAM. Output defaults to the first image's dimensions or 1280×720 without an input. `--size` stretches the entire input to fit. Use the original aspect ratio to avoid distortion. A program can reference up to two images. Supply `-i` in the order of the inputs retained after compilation. If only `image2` survives, pass `-i` once. Use `check` to inspect the input list.

## Dimensions and antialiasing

Try `ffgpu run examples/portrait.ff -i out/sunset.png --aa 4 -o out/portrait.png` for smoother circular masks. 2D defaults to one sample per pixel. `--aa 4` and `--aa 16` evaluate 2×2 and 4×4 subsamples in the fragment expression and combine them with alpha weighting. `shift` continues to use output pixels. This costs more shader work without enlarging intermediate textures. The per-axis cap remains 16,384. The manifest records `samples_per_pixel`. Submit a single-sampled fullscreen triangle. Extra samples cannot recover missing source detail in an existing bitmap.

## Writing a filter

The [duotone filter](../examples/poster.ff) maps luminance between deep teal and pale gold. Unicode variable names are supported.

```ff
ink = rgb8(12, 36, 61)
light = rgb8(255, 222, 148)
tone = smoothstep(0.04, 0.91, luma(image))
opacity(mix(ink, light, tone), alpha(image))
```

[Ink](../examples/ink.ff) uses edge strength as a blend weight. [Layers](../examples/layers.ff) overlays a circular region of a second image onto the first. You can also draw entirely from formulas.

```ff
sky = mix(rgb8(26, 42, 92), rgb8(255, 157, 119), v)
sun = opacity(rgb8(255, 238, 161), circle(.62, .41, .13))
over(sun, sky)
```

## Coordinates, colors and functions

| Expression | Semantics |
|---|---|
| `width`, `height` | Output canvas dimensions in pixels |
| `x`, `y` | Pixel center, with `(0.5, 0.5)` at top left |
| `u`, `v` | `x / width`, `y / height`, between 0 and 1 |
| `image`, `image2` | Straight RGBA at the current coordinate in the corresponding input |
| `rgb(r,g,b)`, `rgba(r,g,b,a)` | Channels usually range from 0 to 1. Alpha defaults to 1 |
| `rgb8`, `rgba8` | Write channels in the 0–255 range. Each is divided by 255 |
| `red(c)`, `green(c)`, `blue(c)`, `alpha(c)` | Extract one scalar channel |
| `gray(c)`, `luma(c)` | Grayscale color preserving alpha, or scalar `0.2126*r + 0.7152*g + 0.0722*b` |
| `invert(c)`, `opacity(c,t)` | Invert RGB while preserving alpha, or multiply alpha by `t` |
| `over(foreground, background)` | Source-over composition of straight colors. Zero resulting alpha produces transparent black |
| `mix(a,b,t)` | `a + (b-a)*t` for colors or scalars. The weight is unclamped |
| `smoothstep(lo,hi,t)` | Normalize, clamp to 0–1 and apply cubic interpolation. Bounds must differ |
| `circle(cx,cy,r)` | Circular coverage with a normalized center. Radius is relative to canvas height so circles stay round on wide canvases |
| `rect(left,top,right,bottom)` | Rectangular coverage in normalized coordinates. Both shape functions smooth edges over about one pixel |
| `sample(image,s,t)` | Read an original texture at normalized coordinates. Use `sample(image,1-u,v)` for a horizontal flip. The first argument must be an original input |
| `shift(expr,dy,dx)` | Evaluate at an integer output pixel offset, row first. Use constants from −16,384 to 16,384. Out-of-range reads clamp to the edge |
| `blur(expr)`, `sharpen(expr)` | 3×3 binomial blur using the outer product of `[1,2,1]` divided by 16. Sharpen adds the original minus the blur to the original and preserves alpha |
| `edges(expr)` | Scalar Sobel magnitude. Horizontal and vertical responses are each divided by 4. Colors use luminance multiplied by alpha |
| `length(a,b)`, `fract(x)`, `noise(x,y)` | 2D length, fractional part and deterministic noise with smooth interpolation between integer grid points. Noise coordinates are limited to ±2²⁴ |

- Scalar output becomes opaque grayscale. A color contains four `f32` channels. Scalar arithmetic broadcasts to RGBA. To change only RGB use `rgba(red(c)*k,green(c)*k,blue(c)*k,alpha(c))`.
- Supported operations include `+ - * /`, comparisons, `where`, `clamp` and `min max abs relu sqrt exp log tanh sigmoid sin cos floor ceil`. Both branches of `where` are evaluated. Keep intermediate values finite. Image programs exclude `input(...)` declarations, tensor arrays, matrix multiplication and reductions.
- Input and output are straight RGBA with eight bits per channel. Arithmetic uses encoded components without automatic conversion to linear light, ICC color management or HDR output. Output clamps to 0–1. Direct, same-size reads preserve RGB in transparent pixels. Resizing and arbitrary samples use clamp-to-edge bilinear interpolation. Interpolation and blur weight by alpha and convert back to straight colors to avoid bleeding at transparent edges.
- The CPU decodes, encodes PNGs and handles file I/O. The GPU draws one fullscreen triangle with the pixel expression fused in the fragment stage. `shift`, `blur` and `edges` can nest. The compiler expands neighboring coordinates and shares common subexpressions. Nested neighborhoods grow the expression graph. The limits are 8,192 nodes and depth 128. Split larger programs into passes. File intermediates quantize to RGBA8.
- `render` provides a compiler-generated vertex shader for 2D drawing and image processing. [Scene mode](scene.en.md) loads 3D meshes, adds materials and lights, tests depth for occlusion and supports custom vertex and fragment stages.

## Compiling to five targets

```sh
target/release/ffgpu check examples/lens.ff --size 1920x1080
target/release/ffgpu compile examples/lens.ff --size 1920x1080 -o out/lens-shaders
target/release/ffgpu compile examples/lens.ff -t d3d --dxc dxc -o out/lens-d3d
```

Offline compilation requires only a program and output dimensions. `manifest.json` has `kind` set to `render`, with texture names, bindings, actual stage entry points and draw parameters. Each target has `picture.vert` and `picture.frag` stages with target-specific suffixes. Read `stages[].shaders[].entry` for the function name. Use a full-size viewport. Disable blending, culling, depth and multisampling. Draw three vertices, one instance, first vertex 0, without a vertex buffer. Use an RGBA8 UNORM color target to avoid another sRGB conversion of encoded colors.

| Backend | Graphics resource contract |
|---|---|
| OpenGL 4.1 | `.vert` and `.frag` contain GLSL 4.10. Use the texture units and uniform names from fragment `samplers` with `glUniform1i`. Ensure complete RGBA8 textures, for example by setting the minification filter to `GL_NEAREST`. Row 0 of uploads and `glReadPixels` corresponds to the top edge. Adjust Y for window coordinates when drawing directly to the default framebuffer |
| Vulkan | `.spv` contains SPIR-V. Use descriptor set 0, `VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE` and fragment visibility. Set layouts and memory barriers. Integer texel reads require no separate sampler |
| D3D12 | `.hlsl` declares `Texture2D` inputs at `tN, space0`. Use DXC `-HV 2018` and `vs_6_0` or `ps_6_0`. The `--dxc` flag also produces two `.dxil` files |
| Metal | `.metal` uses MSL 2.2. Supply `binding` as the `setFragmentTexture:atIndex:` index. Entry names can match across separate stage libraries |
| WebGPU | `.wgsl` uses bind group 0, `texture_2d<f32>` inputs and `rgba8unorm` output. Automatic layout is supported |

See the [native test host](../tests/render_hosts.mm), [Vulkan host](../examples/native/vulkan_picture.hpp) and [WebGPU loader](../runtime/render.mjs) for actual bindings. On macOS, `--device opengl` uses CGL 4.1 for direct image and scene rendering. Query the current rendering limit with `ffgpu info --backend opengl`. Other native GPU paths go through wgpu according to the platform and build options.

## In an application

### Rust

```rust
use ffgpu::{Gpu, Backend, render::{Picture, load_image, save_png}};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let img = load_image(Path::new("out/sunset.png"))?;
    let p = Picture::compile("gray(image)", img.width(), img.height())?;
    let gpu = Gpu::open(Backend::Auto)?;
    let mut session = gpu.prepare_render(&p, &[img])?;
    let frame = session.run()?;
    save_png(&frame, Path::new("out/mono.png"))?;
    session.upload(&[frame])?;
    let texture = session.draw();
    assert_eq!(texture.width(), p.size()[0]);
    Ok(())
}
```

`session.upload` replaces same-size inputs and preserves the pipeline. `draw` returns a GPU texture. Use `gpu.device()` and `gpu.queue()` for downstream work on that device. `run` also reads back tightly packed RGBA8. `p.render_cpu(&images)` works on a machine without a GPU. `prepare_render_with_options` takes `Options` to control verification, tuning and caching.

### C and C++

In the [header](../include/ffgpu.h), `FFImage` stores tightly packed, top-down RGBA8 bytes. Creation and updates copy data. `ffgpu_renderer_create` accepts the program, output width and height, input array, count and device name. `ffgpu_render` reads back `width * height * 4` bytes. `ffgpu_render_png` writes a PNG directly. `ffgpu_renderer_write` replaces same-size inputs. Call `ffgpu_renderer_free` when finished. On failure use `ffgpu_error()` for the thread-local error. Use one caller per renderer at a time.

This [example](../examples/render.cpp) passes the first program's in-memory image to another program and saves an icon with transparency. On macOS, build it as follows.

```sh
clang++ -std=c++17 -Iinclude examples/render.cpp -Ltarget/release -lffgpu -Wl,-rpath,@executable_path/release -o target/render-example
target/render-example out/badge.png auto
```

### WebGPU

Run `node scripts/preview.mjs` to create `out/ffgpu-render.html`. The standalone page defaults to a 1920×1080 canvas and contains six precompiled programs and CPU reference images. It needs no external scripts or network access. With WebGPU available, replace images, compare effects and save PNGs. Imported images are center-cropped. Without WebGPU, the page shows offline samples and disables image import. For original dimensions, use the CLI's `render` command.

Your own page can also load the exported package. This code assumes a WebGPU-enabled page serving the module and manifest and a `canvas` element.

```sh
target/release/ffgpu compile examples/lens.ff --size 1280x720 -t webgpu -o out/web-lens
```

```js
import {loadPicture} from "./runtime/render.mjs";

const adapter = await navigator.gpu.requestAdapter();
if (!adapter) throw new Error("WebGPU is required");
const device = await adapter.requestDevice();
const lens = await loadPicture(device, "./out/web-lens/manifest.json");
canvas.width = lens.width;
canvas.height = lens.height;
const context = canvas.getContext("webgpu");
context.configure({device, format: "rgba8unorm", alphaMode: "opaque"});

// pixels is a Uint8Array with imageWidth * imageHeight * 4 bytes.
const image = {width: imageWidth, height: imageHeight, data: pixels};
lens.draw({image}, context.getCurrentTexture());
```

Inputs can also be `GPUTexture` objects on the same device. Without a destination, `draw` returns a session-owned texture. `await lens.run({image})` returns tightly packed RGBA bytes suitable for transparent PNG export. Call `lens.destroy()` to free session resources. The application owns any textures it supplies.

## Automatic tuning and timing

```sh
target/release/ffgpu run examples/lens.ff -i out/sunset.png --device gpu --verify --bench 21 --json -o out/lens.png
node scripts/render_benchmark.mjs metal > out/render-benchmark.json
```

The `generic` sampler selects direct reads or bilinear sampling based on texture dimensions. The runtime's `sized` code specializes for known inputs, eliminating size checks and using integer coordinates for matching dimensions. Programs with no inputs have one draw implementation. Offline export uses generic sampling to accept different input sizes.

- `--tune auto` checks the cache first. On a miss with input textures and 65,536 to 16,777,216 output pixels, the runtime measures both plans. Other sizes default to specialization to minimize extra readbacks. `off` prefers size specialization and `baseline` forces generic sampling. `refresh` measures again and is the default for `--bench`.
- Candidates share input and output textures. The tuner compares RGBA values, warms each plan three times and rotates measurement order. It picks the valid plan with the lowest median draw time, using seven rounds each by default. `--verify` compares against CPU with a maximum per-channel difference of 2/255. Otherwise the first runnable GPU plan is the reference. Cache keys include device data, compiler version, shaders and texture sizes. `--no-cache` disables cache I/O.
- `--bench N` warms the selected plan three more times and measures N complete draws. Timing uses GPU timestamps where available or submission through queue synchronization otherwise. `--json` reports decoding, session preparation, one draw with readback and PNG writing separately. Preparation can include compilation, uploads, tuning and CPU verification.
- Selection is limited to supported candidates. Inputs, temperature, clock frequency and concurrent work affect the result. Offline exports and the browser preview do not inherit a particular machine's tuning.

### An Apple M4 Pro measurement

This release build used Metal, CPU pixel verification and 21 GPU timestamp rounds, with the tuning cache disabled. The first two timing columns come from one comparison. The third measures the selected plan again separately. The largest channel difference across examples was 1/255. The [full JSON](render-m4-pro.json) includes parameters, timing ranges and stage costs.

| Example | Generic µs | Size-specific µs | Remeasured µs | Draw with readback ms | PNG write ms |
|---|---:|---:|---:|---:|---:|
| Sunset 1920×1080 | One plan | — | 1180.21 | 4.13 | 14.94 |
| Glass sphere 1920×1080 | 279.25 | 274.21 | 207.08 | 0.90 | 13.18 |
| Duotone 1920×1080 | 111.88 | 107.54 | 25.83 | 0.81 | 13.96 |
| Blur 1920×1080 | 126.33 | 109.29 | 83.33 | 0.80 | 14.62 |
| Ink 1920×1080 | 419.96 | 357.00 | 79.83 | 0.85 | 6.14 |
| Two layers 960×540 | 35.04 | 31.92 | 30.96 | 0.36 | 2.83 |

Timing shifted considerably between tuning and the separate run. Compare plans within the same round when calculating speedups. The glass sphere also took 13.05 ms to decode and 230.67 ms to prepare with verification and tuning. Reuse sessions for continuous rendering and display textures directly to reduce readback and encoding costs.
