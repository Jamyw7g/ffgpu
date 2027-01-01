# FFGPU 3D rendering

[Chinese](scene.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

The [standalone examples for five backends](backends.en.md) take one scene through compilation, resource binding and rendering.

Run any of these commands from the project root. The first needs a model file. The second uses no external assets. When building from source, run `cargo build --release --locked` first.

```sh
target/release/ffgpu run examples/models/vase.glb -o out/vase.png
target/release/ffgpu eval 'draw(sphere(), rgb8(255,114,47))' -o out/ball.png
target/release/ffgpu run examples/studio.ff --size 1440x864 -o out/studio.png --depth-out out/depth.png --depth-raw out/z.f32
```

| [Mountain and sea · Scene source](../examples/studio.ff) | Depth buffer from the same frame |
|---|---|
| ![Glazed vase, ceramic ring and metallic sphere](studio.png) | ![Depth preview with bright near and dark far surfaces](studio-depth.png) |

Metal rendered the images above with nine indexed draws and 93,682 triangles. Each output pixel has four subsamples. A final fullscreen draw resolves color and depth. A [2D program](../examples/models/glaze.ff) generated the vase pattern embedded in the [GLB model](../examples/models/vase.glb). A fragment expression draws the floor contact shadows at positions specified for this layout. Automatic shadow maps are unavailable.

## Generating an interactive page with one command

```sh
target/release/ffgpu view examples/models/vase.glb -o out/vase.html
target/release/ffgpu view examples/studio.ff examples/wave.ff examples/boat.ff --time .75 --size 960x540 -o out/collection.html
```

`view` defaults to `out/scene.html`, 1920×1152 and four samples. You can copy the standalone HTML anywhere. The compiler packages scene source, processed meshes and textures, WebGPU shaders and a CPU reference frame. A model supplied directly appears as a one-line `draw` expression. Shaders that use `time` enable a play button. Generation requires neither a local GPU nor Node.js. Check that you can share the bundled source and models before publishing.

Open `out/ffgpu-scene.html` in the binary bundle for six examples, or run `node scripts/scene_preview.mjs` from source. The offline page embeds six scenes with shaders, models and color, depth and outline reference images. Browsers with WebGPU and gzip decompression support orbiting, zooming, animation playback and frame export. Other browsers display CPU rasterizer references.

## From one line to a scene

All `.ff` snippets below use [examples](../examples) as their asset directory. File paths are relative to the source file. With CLI `-e` they start at the working directory.

```ff
draw("models/vase.glb")
```

By default the compiler centers the model's bounding box and scales the longest axis to two scene units. Omit the material to preserve embedded materials and textures. Pass your own `.obj`, `.gltf` or `.glb` directly to `run`, or store a model in a variable to draw it repeatedly.

```ff
camera([1.4, 1.7, 5], [0, .2, 0], fov=36)
background(rgb8(20, 40, 54))
ambient(.3)
sun([-.6, 1, .8], power=2.6)
point([1.5, 2, 1], power=6, color=[1, .7, .42])

pot = model("models/vase.glb", fit=2)
brass = material(rgb8(222, 162, 67), metal=.82, rough=.24)
draw(pot, at=[-.68, .35, 0])
draw(sphere(.58), brass, at=[.78, -.07, .2])
draw(plane(12), rgb8(202, 213, 202), at=[0, -.65, 0])
```

The first `draw` argument is a model or path. The optional second argument accepts `material(...)`, a color vector or a grayscale value and overrides all submaterials for this draw. `scale` takes a scalar or 3D vector with nonzero components. Transforms apply scale, rotations around X, Y and Z in that order, then translation by `at`. `rotate=[0,30,0]` uses degrees. Draws can share mesh data with independent transforms and shaders.

### Geometry and files

| Expression | Meaning |
|---|---|
| `sphere(radius=1, segments=64)` | Sphere with 6 to 512 segments |
| `cube(size=1.5, bevel=0)` | Cube. `bevel` is the rounding radius. Rounded edges use five segments by default. Adjust with `segments` |
| `plane(size=5, segments=1)` | Plane in XZ. Use `plane(3, 128)` for a denser vertex displacement grid |
| `torus(radius=.8, tube=.25, segments=80)` | Torus around the Y axis. `tube` is the tube radius |
| `cylinder(radius=.75, height=1.5, segments=64)` | Y-axis cylinder. `top` controls the top radius. `cone()` defaults to a zero top radius |
| `triangle(a,b,c)` | Triangle from three local 3D coordinates |
| `model("models/skiff.obj", fit=0)` | Preserve the file's scale, origin and node transforms. Positive `fit` centers and uniformly scales the whole model using its bounding box |

- The [OBJ example](../examples/boat.ff) supports positions, UVs, normals, negative indices, triangles and convex polygons suitable for fan triangulation. The importer reads `mtllib` and `usemtl`. MTL support includes `Kd`, `Ke`, `d`, `Tr`, `Ns`, `Pr`, `Pm`, `map_Kd`, `map_Ke` and `norm`. Put the filename directly on each map line. OBJ V coordinates flip on import.
- The [glTF example](../examples/tiles.ff) reads the default scene or the first if unspecified. Static node hierarchies, mesh instances, indexed and non-indexed triangle lists, strips and fans are supported. Inputs can be local files, base64 data or embedded GLB data. The loader reads metallic-roughness materials, vertex colors, normals, tangents, occlusion, emission, three alpha modes and `KHR_materials_unlit`. Missing normals and tangents can be reconstructed from geometry.
- Keep external resources within the relevant model or material directory. The importer works offline. Textures may be PNG, JPEG or WebP. Sampling uses `TEXCOORD_0` with repeat addressing, bilinear filtering and mip level zero. Unsupported glTF features include separate samplers, animation playback, skinning, morph weights, sparse accessors and compressed meshes. Convert animated or compressed assets to static uncompressed triangle meshes before import.
- A scene allows up to 4,096 draws, 4 million loaded vertices and 12 million submitted indices. Each dimension is 1–16,384 pixels. Decoded textures together must fit in 256 MiB. Device limits may be lower.

### Camera and lights

The default coordinate system is right-handed with Y up. The default camera is equivalent to `camera([2.4,1.6,4], [0,0,0], fov=38, near=.05, far=200, up=[0,1,0])`. `fov` is the vertical field of view in degrees. `ortho=3` switches to orthographic projection spanning three scene units vertically. The output aspect ratio determines width. `near` must be positive and smaller than `far`.

`background(rgb8(15,29,46))` sets the clear color and also accepts RGBA. `ambient(.35)` sets ambient light and can take an RGB vector. Add up to eight direct lights.

| Expression | Lighting |
|---|---|
| `sun([-.6,1,.8], power=3, color=[1,1,1])` | Directional light. The vector points from the surface toward the light and is normalized automatically |
| `point([1,2,1], power=14, color=[1,.8,.5])` | Point light in world space with inverse-square falloff |

With no explicit lights the compiler adds a warm directional light. Use `sun(power=0)` for ambient light alone. Camera, background, depth settings and lights apply to the whole scene. These settings, material properties and geometry parameters are determined at compile time. Camera position, target and time can be updated at runtime.

### Materials and colors

```ff
tile = material(texture="models/pattern.png",
                normal_map="models/normal.png", orm="models/orm.png",
                metal=.8, rough=.65)
draw(cube(1.6, bevel=.12), tile, rotate=[8, 24, 0])
```

The first `material` argument is base color, defaulting to white. Bare primitives have a light gray-blue material. `metal` defaults to 0 and `rough` to .43, both in the 0–1 range. The R channel in `orm` controls ambient occlusion. G and B multiply `rough` and `metal` respectively. Set both factors to 1 to use texture values directly. `normal_map` supplies tangent-space normals. `emission` controls linear emissive intensity. `unlit=true` returns the base color directly.

Color parameters, base color textures and emissive maps decode from sRGB. Vertex colors and light values are linear. Lighting uses the GGX microfacet distribution and Schlick approximation, with a minimum roughness of .09. `shaded` and `base` are encoded RGB. `sample` returns sampled RGBA. Fragment output clamps to 0–1 and writes RGBA8 UNORM. Transparency blends encoded values in that target. Antialiasing uses supersampling (SSAA). MSAA, HDR output and tone mapping are unavailable.

## Custom vertex and fragment shaders

The vertex stage adjusts position and normal. The fragment stage controls color for each covered pixel. Customize only the parts you need and keep the other defaults. This program displaces a plane and interpolates wave height into the fragment stage.

```ff
p = 5*x + 2*z - 2.4*time
wave = .2*sin(p)
vertex = position + [0, wave, 0]
tint = mix(rgb8(20, 72, 192), rgb8(63, 241, 207), varying.x)
fragment = tint * shaded
draw(plane(3.3, 128), [1,1,1],
     normal=[-cos(p), 1, -.4*cos(p)], varying=.5 + 2.5*wave)
```

Set time in seconds with `--time .6`. The amplitude is .2, so `.5 + 2.5*wave` lies between 0 and 1. Slopes in both directions define the normal as vertices move. See the [complete example with grid lines](../examples/wave.ff).

Top-level `vertex` and `fragment` apply to subsequent draws. Per-draw `vertex=` and `fragment=` override those defaults. Here the vertex shader provides homogeneous clip coordinates and the fragment shader cuts a round hole.

```ff
tri = triangle([-.84,-.8,.38], [.84,-.8,.38], [0,.85,.38])
draw(tri, vertex=vec4(position,1), varying=uv,
     fragment=[varying.xy, 1-depth],
     discard=length(varying.xy-.5) < .105)
```

| Expression or argument | Convention |
|---|---|
| `vertex` returns 3 components | Deformed local position. The engine applies model, view and projection transforms. Fragment `position` and `world` reflect the deformation |
| `vertex` returns 4 components | Direct clip coordinates. `project(p)` applies the default projection. Fragment local and world positions still derive from the original vertex. Pass additional deformed coordinates with `varying` |
| `normal=` | Local 3D vertex normal, transformed with the inverse transpose. Defaults to the mesh normal |
| `varying=` | One custom vertex value of 1–4 components, zero-padded to four and perspective-correctly interpolated. Read `varying.x`, `varying.xyz` or other swizzles in the fragment stage |
| `fragment` returns 1, 3 or 4 components | Grayscale, RGB or RGBA. Grayscale and RGB preserve material alpha. Defaults to `shaded` |
| `discard=` | A nonzero fragment expression discards the pixel and skips both color and depth writes |
| `write_depth=` | Controls depth writes for this draw. Read-only depth is useful for transparent surfaces |

### Available variables and functions

| Stage | Names and semantics |
|---|---|
| Both | `position` and `x y z` are local position and components. `uv` and `u v` are texture coordinates and components. `color` is vertex RGBA. `eye` is the camera's world position. Also available are `time`, `width`, `height`, `pi`, `true` and `false` |
| Vertex | `normal` is a local normal. `project(vec3)` returns homogeneous coordinates. Positions with `-w ≤ x,y ≤ w` and `0 ≤ z ≤ w` are inside the frustum |
| Fragment | `world` is world position. `normal` is the world normal after normal mapping. `view` points toward the camera and is fixed in orthographic projection. `base` is base color, `alpha` is opacity and `shaded` is the built-in lighting result. `depth` is device depth. `varying` is the custom interpolated vector |
| Fragment sampling | `sample(uv)` or `sample(u,v)` reads the base color map from a top-left origin. The material needs this texture. See [animated sampling and rim lighting](../examples/paint.ff) |

Use `[x,y,z]`, `[uv,1]`, `vec2/vec3/vec4`, `rgb/rgba` or `rgb8/rgba8`. The 8-bit constructors divide every component by 255. Swizzles like `.xy`, `.zyx`, `.rgb` and `.a` extract or reorder components. Arithmetic and comparisons are componentwise and broadcast scalars. Comparisons return 0 or 1.

- Arithmetic and comparisons include `+ - * /`, `< <= > >= == !=`, `abs`, `sign`, `min`, `max`, `pow`, `sqrt`, `exp`, `log`, `floor`, `ceil`, `fract`, `sin`, `cos` and `tan`. Trigonometric functions take radians.
- For clamping, interpolation and selection, use `clamp(x,lo,hi)`, `saturate(x)`, `step(edge,x)`, `smoothstep(lo,hi,x)`, `mix(a,b,t)` and `where(condition,a,b)`. Both `where` branches may be evaluated. Avoid division by zero in either branch.
- Vector operators include `dot`, `cross`, `normalize`, `length`, `distance` and `reflect`. `cross` takes 3D vectors. Shaders use finite 32-bit floats. Avoid equality tests and discontinuities for boundaries that require pixel-level agreement across devices.
- The compiler checks dimensions and stage availability. Expression graphs allow 16,384 nodes and depth 128. Shaders are expressions. User loops, arbitrary GPU memory writes, custom vertex layouts and multiple render targets are unavailable.

## Depth, transparency and occlusion

The [depth example](../examples/depth.ff) draws a near red triangle before a far blue triangle. Change `depth(true)` on the first line to `depth(false)` to let the later blue triangle cover the center.

- D32F is enabled by default, cleared to 1 and tested with strict less-than. Opaque surfaces test and write depth. `depth(false)` makes tests always pass globally and disables depth writes. `write_depth=false` disables writes for one draw.
- `material(alpha=.5)` enables straight-alpha blending by default. When only a texture or custom fragment supplies transparency, set `blend=true` explicitly. `cutoff=.5` discards material alpha below the threshold and treats survivors as opaque. `cutoff` defaults to 0. A four-component fragment can change output alpha. Material settings still determine blending.
- Opaque draws follow source order. [Transparent draws](../examples/transparency.ff) follow in stable far-to-near order along the viewing direction using transformed bounding box centers. They read depth without writing by default. Camera updates trigger sorting. Intersecting surfaces, large vertex displacements or transparent triangles within one mesh may need manual splitting.
- `--depth-out` maps written depths for the frame to grayscale levels 35–255. Near surfaces are brighter and untouched regions are black. `--depth-raw` writes `.f32` or `.bin` with one little-endian f32 per pixel in top-down row-major order without a header or padding.
- Device depth `z` ranges from 0 to 1. Under the default projection, positive distance along the viewing axis is `near*far / (far - z*(far-near))` for perspective and `near + z*(far-near)` for orthographic projection. Custom 4D clip coordinates can change this mapping.

## Dimensions and antialiasing

The previous 8,192 per-axis cap was hard-coded and matched [WebGPU's default 2D texture limit](https://www.w3.org/TR/webgpu/#limits). The compiler now accepts 1–16,384 pixels per axis. Execution also checks device limits such as texture dimensions and buffer sizes. Run `ffgpu info` for native device information. On WebGPU use `requestGraphicsDevice(adapter)` in the [image module](../runtime/render.mjs) to request larger limits when needed. A single 16,384×16,384 RGBA8 image occupies 1 GiB before depth, temporary textures or readback.

Diagonals and thin lines show aliasing when sampled only once per pixel. Magnifying the old fixed 1120×672 preview made this particularly visible. A larger size limit leaves small-image sampling unchanged. Use `--aa` to increase sampling at the same output dimensions.

| Option | Samples per pixel | Maximum output per axis |
|---|---|---|
| `--aa 1` | 1 | 16,384 |
| `--aa 4` | 2×2 | 8,192 |
| `--aa 16` | 4×4 | 4,096 |

`run`, `compile`, `view`, `scene` and the high-level `Program` default to four samples when neither axis exceeds 4,096 and the output contains at most 8,388,608 pixels. Larger scenes default to one. `Scene::compile` and the legacy C scene API default to one sample. Rust callers can use `scene.set_aa(4)?`. Supersampling cost grows with the internal pixel count. API attachments remain single-sampled.

```sh
target/release/ffgpu run examples/studio.ff --size 1920x1152 --aa 4 -o out/smooth.png
target/release/ffgpu compile examples/studio.ff --size 1920x1152 --aa 4 -t all -o out/smooth
target/release/ffgpu run examples/studio.ff --size 16384x9830 --aa 1 -o out/large.png
```

`samples_per_pixel` specifies samples per output pixel. With a null `resolve`, render directly to `output`. Otherwise draw into sampleable RGBA8 and D32F textures at `resolve.width` by `resolve.height`. In the second pass use `resolve.stages` and bind the textures at `color_binding` and `depth_binding`. Draw a fullscreen triangle at output size with blending off, depth comparison `always` and writes enabled. Color is alpha-weighted and depth uses the nearest subsample. Ensure writes are visible to sampling between passes in each API. All five [standalone hosts](backends.en.md) handle this branch.


## Compiling to five backends

```sh
target/release/ffgpu check examples/studio.ff --json
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-shaders
target/release/ffgpu compile examples/paint.ff --time .5 -t d3d --dxc dxc -o out/paint-dx12
target/release/ffgpu compile examples/wave.ff -t webgpu --variants -o out/wave-web
```

Omit `-t` for all five targets. D3D emits HLSL by default. Supply the DXC executable with `--dxc` for DXIL and the `program.dx12` and `scene.dx12` indices used by the [standalone D3D12 host](../examples/native/d3d12.cpp). The additional `generic.dx12` index references main shaders where no generic variant exists. Add `--cpp studio` to [generate native draw code](native-code.en.md#3d-scenes). The export is self-contained and needs no further model or `.ff` parsing. In `manifest.json`, `kind` is `scene` and `version` is 1. `animated` indicates shaders that actually use `time`. `time` records seconds at export. Follow `draws` order, selecting geometry and shader pairs via `mesh` and `program`. Read `file`, `entry` and optional `binary` for your target from `programs[i].stages[j].shaders`. With `--variants`, programs with distinct alternative code also contain `generic.stages`.

| Target | Stage files | Host conventions |
|---|---|---|
| OpenGL | GLSL 4.10 `.vert` and `.frag` | Use vertex locations 0–4. Map active constant blocks for both stages to 0. Set texture units by name from `samplers` and upload images without flipping. The shaders adapt Y and Z, so the first offscreen `glReadPixels` row is the image top |
| Vulkan | SPIR-V 1.0 `.vert.spv` and `.frag.spv` | Uniform buffer at set 0, binding 0. Other resources use `SAMPLED_IMAGE`. Use positive viewport height and depth range 0–1 |
| D3D12 | HLSL 2018 `.hlsl`, optional `.dxil` | Input semantics `LOC0` through `LOC4`. Constants at `b0`, textures at `t1` through `t5` in space 0. DXC uses `vs_6_0` and `ps_6_0`. Align constants to 256 bytes and allocate 768 bytes per draw |
| Metal | MSL 2.2 `.metal` | Constant buffer 0 and vertex buffer 1. Describe five attributes and stride in the vertex descriptor. Fragment texture indices match `binding` |
| WebGPU | WGSL `.wgsl` | Bind constants at 0 and all used textures in group 0. Use [scene.mjs](../runtime/scene.mjs) directly |

Meshes use triangle lists, unsigned 32-bit indices and no backface culling. `geometry.samples` describes attachment samples and `samples_per_pixel` describes output samples. Each 64-byte vertex stores `position.xyz`, `normal.xyz`, `uv.xy`, `color.rgba` and `tangent.xyzw` at offsets 0, 12, 24, 32 and 48 as little-endian f32 components. Tangent w encodes handedness.

Each draw has 560 bytes of constants with column-major matrices. The manifest's `uniform.offsets` identifies model, normal and view-projection matrices, eye position, time, materials, lights and other fields. Both stages can access constants. Textures are tightly packed uncompressed RGBA8 UNORM rows. Slots 1–5 hold base color, metallic-roughness, normal, emission and occlusion respectively. The shader reads and interpolates four texels directly without a separate sampler. Bind the slots in each draw's `textures`.

Use RGBA8 UNORM color and D32F depth. Clear once per frame according to `output.clear` and `depth.clear`. Use `depth.compare` and apply `depth_write` and `blend` per draw. Transparent surfaces use `src-alpha` and `one-minus-src-alpha` for color and `one` and `one-minus-src-alpha` for alpha. Raw depth output is device depth in 0–1.

## In an application

### Rust

```rust
use ffgpu::{Backend, scene::{NativeScene, Scene}};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let scene = Scene::load(Path::new("examples/wave.ff"), 960, 540)?;
    let mut renderer = NativeScene::new(&scene, Backend::Auto)?;
    renderer.set_time(0.6)?;
    renderer.set_camera([2.8, 2.5, 4.2], [0.0, 0.0, 0.0])?;
    let frame = renderer.run()?;
    frame.color.save("wave.png")?;
    frame.depth_image().save("wave-depth.png")?;
    Ok(())
}
```

`Scene::compile(source, root, width, height)` accepts source in memory. `Scene::render_cpu()` returns a `Frame` in the same format. Control device tuning and verification with `NativeScene::new_with_options`. Select `Backend::Opengl` for native macOS OpenGL.

To keep data on the GPU, call `Gpu::open(Backend::Auto)?.prepare_scene(&scene)?` to obtain a specialized `SceneSession`. Use `draw()` to submit and reuse `color()` and `depth()` in later GPU work. You can also call `encode(&mut encoder)` to record into a command encoder on the same device. `run()` draws again and reads back for CPU access. Create a session once and update the camera and time in the frame loop.

### Feeding 3D output directly into a 2D filter

[scene_filter.rs](../examples/scene_filter.rs) records mesh rendering and outlines from [ink.ff](../examples/ink.ff) into the same GPU command stream. The intermediate image stays on the device. Run `cargo run --release --example scene_filter` to reproduce this image.

![Outline postprocessing on a still life](studio-ink.png)

```rust
let scene = gpu.prepare_scene(&model)?;
let ink = gpu.prepare_render_textures(&effect, &[scene.color()])?;
let mut encoder = gpu.device().create_command_encoder(&Default::default());
scene.encode(&mut encoder);
ink.encode(&mut encoder);
gpu.queue().submit([encoder.finish()]);
```

Subsequent filters on the same device can read `ink.color()`. Use `ink.read()?` for the final frame. `prepare_render_textures` takes sampleable single-layer, single-sample RGBA8 UNORM textures and specializes for their dimensions without a preliminary draw or readback. Update external textures upstream. This session's `upload` cannot overwrite them.

### C and C++

`FFScene` in the [header](../include/ffgpu.h) represents a scene session. The [complete example](../examples/scene.cpp) uses RAII for cleanup. On macOS run these commands.

```sh
cargo build --release --locked
clang++ -std=c++17 -Iinclude examples/scene.cpp -Ltarget/release -lffgpu -Wl,-rpath,@loader_path/release -o target/scene-example
target/scene-example examples/studio.ff out/scene.png metal
```

`ffgpu_scene_load` takes a scene or model file. `ffgpu_scene_create` takes an in-memory program and asset directory. Call `ffgpu_scene_set_time` and `ffgpu_scene_set_camera` on the creating thread. Use `ffgpu_scene_render` to get `width*height*4` RGBA bytes and optionally `width*height` depth floats. `ffgpu_scene_render_png` saves to disk. Finish with `ffgpu_scene_free`. Creation failure returns null. Integer functions return -1 on failure. Read `ffgpu_error()` immediately. Device names are `auto`, `cpu`, `gpu`, `metal`, `vulkan`, `d3d` and `opengl`. Availability depends on the platform.

The Windows x64 bundle includes `ffgpu.dll`, `ffgpu.lib` and `libffgpu.dll.a`. From a Visual Studio x64 developer shell run `cl /std:c++17 /EHsc /Iinclude examples\scene.cpp target\release\ffgpu.lib /Fe:target\release\scene-example.exe`. Keep the executable beside the DLL. `scripts\check-d3d12.cmd` is the device test for the Windows package. See [validation](validation.en.md) for coverage.

### WebGPU

First generate `out/wave-web` using the `compile` command above. This browser module loads a same-origin directory with paths relative to the project root. The caller supplies `canvas`.

```js
import {loadScene} from "./runtime/scene.mjs";
const adapter = await navigator.gpu.requestAdapter();
const device = await adapter.requestDevice();
const scene = await loadScene(device, "./out/wave-web/manifest.json");
canvas.width = scene.width;
canvas.height = scene.height;
const context = canvas.getContext("webgpu");
context.configure({device, format: "rgba8unorm", alphaMode: "opaque"});
scene.setTime(.6);
scene.draw(context.getCurrentTexture());
```

`draw()` writes to `scene.color` and `scene.depth` by default. Use `encode(encoder, dest)` to append to your own command sequence. `setCamera(eye,target)` updates the view and transparency order. `await scene.run()` renders again and returns `{width,height,color,depth}` with `color` as Uint8Array and `depth` as Float32Array. Wait for one readback to finish before starting the next. Call `scene.destroy()` to free resources. The third loader argument accepts a custom `readBytes(URL)` function. The fourth supports `{tune:"auto", samples:7}`. Only load trusted packages.

The WebGPU [2D API](../runtime/render.mjs) can also read 3D color textures directly. Run `target/release/ffgpu compile examples/ink.ff --size 1280x720 -t webgpu -o out/ink-web` to match `wave-web` and add the following to the same module.

```js
import {loadPicture} from "./runtime/render.mjs";
const ink = await loadPicture(device, "./out/ink-web/manifest.json");
ink.draw({image: scene.draw()}, context.getCurrentTexture());
```

## Automatic tuning and measurements

The compiler folds constants, shares common subexpressions and removes unused expressions. Fragments that ignore `shaded` can skip built-in lighting. Unused PBR map channels can be omitted. Matching programs and material features share shaders. Meshes and textures can be reused. GPU sessions retain uploaded geometry, textures and pipelines.

| Native option | Behavior |
|---|---|
| `--tune baseline` | Generic plan with a light loop and modulo texture wrapping |
| `--tune off` | Static specialization. Unroll lights by count and type, and simplify addressing because bilinear sampling crosses at most one wrap boundary |
| `--tune auto` | Default. Read the local cache and measure suitable scenes on a miss. Prefer the static plan below 65,536 pixels, above 8,388,608 pixels or when mesh and texture bytes summed across draws exceed 128 MiB |
| `--tune refresh` | Ignore old results and repeat comparison and timing. Prepare identical programs only once |
| `--verify` | Also check the current frame's color and depth with an independent CPU rasterizer |
| `--bench 21 --json` | Retune by default, measure each candidate for 21 rounds and remeasure the selected plan separately. Supports 3–101 rounds. Add `--verify` for CPU comparison |

Before timing, reject candidates with any color difference over 3/255 or depth difference over 0.00002. After three warmups, alternate measurements and pick the valid candidate with the lowest median draw time. The default is seven rounds. `.ffgpu/scene-*.json` stores the plan name only. Cache keys cover device, compiler version, program, resolution, mesh counts, texture sizes, draw parameters and camera. They omit time and full texture and vertex contents. Time changes reuse the cache. A new camera affects a new session's cache lookup. Moving within an existing session requires no recompilation. Set `--cache` to choose a directory or `--no-cache` to disable cache I/O.

WebGPU `loadScene` measures only packages with distinct `generic` code. Its `auto` mode runs by default up to 8,388,608 pixels. It compares queue synchronization times. Results stay in the current session's `scene.report`. Offline `compile` runs without device tuning.

These historical `--aa 1` results show median draw times for [studio.ff](../examples/studio.ff) at 1280×768 on an Apple M4 Pro, in microseconds over 21 rounds. All timings exclude loading, compilation, CPU verification, readback and PNG encoding. OpenGL wall time includes submission and waiting. Metal and Vulkan use GPU timestamps. The different timing methods preclude ranking APIs from this table.

| Backend | Generic | Specialized | Selected plan remeasured | Timing source |
|---|---:|---:|---:|---|
| Metal | 193.46 | 165.92 | 151.88 | GPU timestamps |
| Vulkan via MoltenVK | 204.88 | 175.75 | 181.38 | GPU timestamps |
| OpenGL 4.1 | 484.13 | 431.29 | 319.08 | Wall clock with synchronization |

The [full results](scene-m4-pro.json) include 12 comparisons across three APIs for a sphere, multi-texture glTF, custom shaders and a still life, plus a separate 31-round measurement of the early single-sampled still life. Metal `tiles` and OpenGL `ball` selected generic code. The others selected specialized code. Device load, frequency and driver caching can shift separate timings. Selection covers the implemented equivalent candidates and cannot guarantee a global optimum.

```sh
target/release/ffgpu run examples/studio.ff --device metal --size 1280x768 --aa 1 --verify --bench 21 --json --no-cache -o out/bench.png
node scripts/scene_benchmark.mjs metal vulkan opengl
```

The script takes a list of available native backends or selects a GPU automatically. In the macOS arm64 binary package run `scripts/ffgpu-vulkan scene examples/studio.ff --verify -o out/studio-vk.png`. This launcher selects Vulkan and sets local loader and driver paths for the child process. From source enable `--features moltenvk` and configure the Vulkan Loader and MoltenVK. On Windows run `node scripts/scene_benchmark.mjs d3d`. Results go to `out/scene-benchmark.json`. See [validation and reproduction](validation.en.md) for verified coverage.
