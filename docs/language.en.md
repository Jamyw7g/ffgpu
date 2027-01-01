# FFGPU 0.3.2 language reference

[Chinese](language.md) · **English** · [Contents](README.en.md) · [Backend compatibility](compatibility.en.md)

FFGPU describes tensor operations, pixel programs and 3D scenes in plain-text `.ff` files. Write the computation or drawing rules first, then choose who owns the device. [Direct calls through `Runtime`](integration.en.md) return arrays, colors and depth. The [standalone compiler](native-code.en.md) emits shaders, resources and native calling code for five backends. Both paths read the same source.

[Start](#first-program) · [Syntax](#shared-syntax) · [Tensors](#tensor-operations) · [Pictures](#2d-pictures) · [Scenes](#3d-scenes) · [Errors](#common-errors) · [Backend compatibility](compatibility.en.md)

## First program

[`examples/affine.ff`](../examples/affine.ff) asks the host for five numbers named `x`. It doubles each number, adds one and uses `relu` to replace negative values with zero. The final line is the result.

```ff
x = input(5)
relu(x * 2 + 1)
```

Run from the root of the project or binary distribution. For a source checkout, run `cargo build --release --locked` first. On Windows use `target\release\ffgpu.exe` and quote `'@examples/affine.json'` in PowerShell.

```sh
target/release/ffgpu check examples/affine.ff --json
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

`check` inspects the type and shape. `run` reads `{"x":[-3,-1,0,2,5]}` and returns shape `[5]` with values `[0,0,1,5,11]`. `compile` needs only the input shape. It emits `manifest.json`, target shaders, four C++17 headers and a WebGPU module. Change the five values without recompiling. Recompile when the input shape changes.

### How program kinds are selected

| Kind | One line | Result |
|---|---|---|
| `compute` | `relu([-1,0,2])` | Shape `[3]` and values `[0,0,2]` |
| `render` | `rgb(u,v,.35)` | One RGBA8 color per output pixel |
| `scene` | `draw(sphere(),rgb8(255,114,47))` | RGBA8 color and one `f32` depth per pixel |

The [front end](../src/program.rs) applies the following rules in order. Override inference with `--kind compute`, `--kind render` or `--kind scene`.

1. A `draw(...)` call selects a scene. The native file loader can also open an OBJ, glTF or GLB file as a scene.
2. Tensor shapes supplied by the host, `input(...)`, `@` or array literals select compute. This allows `image = input(3,3)` to name a matrix.
3. Free pixel variables, picture functions, a canvas size or an antialiasing option select a picture. Remaining expressions default to compute.

For example, `0.5` can be a scalar or a solid gray image. A bare `x` reads the horizontal pixel coordinate. Declare `x` with `input` or supply a tensor with that name to treat it as an array.

```sh
target/release/ffgpu eval '0.5' --device cpu
target/release/ffgpu eval '0.5' --kind render --size 256x128 --device cpu -o out/gray.png
target/release/ffgpu eval 'relu(x)' --data '{"x":[-1,2]}' --device cpu
```

## Shared syntax

- Files use UTF-8. `#` starts an end-of-line comment. Separate top-level statements with newlines or semicolons. Lines can wrap inside parentheses and brackets.
- Names are case-sensitive. Start with a letter or underscore and continue with letters, digits or underscores. Unicode letters are valid. Define names before use and bind each once. Give each intermediate result a new name.
- Write numbers as `3`, `.25`, `-1.5` or `2e-3`. Visible numeric values use finite 32-bit floats. Dimensions, shapes and some arguments have extra integer or constant constraints.
- Compute and pictures return the last statement, including an assignment. Scenes submit one or more `draw` calls. There is no `return`, reassignment, user-defined function, general loop or arbitrary memory store.
- Compute and picture functions take positional arguments. Scene commands and mesh and material constructors also take named arguments after any positional ones. Use double quotes for paths such as `model("models/vase.glb")`. Resolve paths relative to the source file.

### Operator precedence

| Highest first | Syntax | Meaning |
|---|---|---|
| 1 | `(x)`, `f(x)`, `p.xyz` | Grouping, calls and scene vector fields |
| 2 | `-x` | Unary negation |
| 3 | `* / @` | Multiply, divide, matrix product. Only compute supports `@` |
| 4 | `+ -` | Add and subtract |
| 5 | `< <= > >= == !=` | Element or component comparisons. True is 1 and false is 0 |

Binary operators at the same precedence associate left to right. Avoid chained comparisons. Use `(x > 0) * (x < 1)` for two simultaneous conditions. `where(condition,a,b)` selects `a` for a nonzero condition and `b` otherwise. **Both branches can be evaluated.** Keep division, square roots and logarithms valid in both.

### Expressions that change with context

| Expression | Compute | Picture | Scene |
|---|---|---|---|
| `[1,2,3]` | Rank-one tensor | Use `rgb` for color | Three-component vector |
| `x`, `u` | Host inputs or variables | Pixel x and normalized x | First component of local position and UV |
| `rgb(r,g,b)` | Unavailable | Four channels with alpha 1 | Three-component vector |
| `shift(a,dy,dx)` | Offset matrix indices by integer literals | Reevaluate at a nearby pixel with constant integer offsets | Unavailable |
| `sample` | Unavailable | `sample(image,u,v)`, original input with edge clamping | `sample(uv)`, repeating base color map in the fragment stage |
| `length` | Unavailable | `length(dx,dy)` | `length(vector)` |
| `max` | `max(a)` global reduction, `max(a,b)` elementwise | Binary, per component | Binary, per component |

## Tensor operations

### Data and shapes

Tensors are contiguous and row-major. A scalar has shape `[]` and contains one value. `input()` declares a scalar, `input(4)` a four-element vector and `input(2,3)` a two-by-three matrix. Dimensions must be positive integer literals. A tensor can have up to six axes and 33,554,432 `f32` elements, or 128 MiB.

- Array literals contain nonempty, rectangular lists of numbers. A trailing comma is allowed. `[[1,2],[3,4]]` is a 2×2 matrix. Supply larger buffers from the host.
- Assign `input` on its own. Names and shapes must match JSON or host inputs. Without a declaration, the compiler needs shapes from `--data`, `Compiler.shapes` or runtime arguments. Native and browser direct calls can infer the length of an undeclared vector.
- Broadcasting aligns dimensions from the right. Matching dimensions and dimensions of size one are compatible. Missing leading axes count as ones. Shapes `[8,1,64]` and `[3,64]` broadcast to `[8,3,64]`. The compiler maps each output index to the original data.

```ff
a = [[1], [2], [3]]
b = [10, 20]
a * b
```

The inputs in [broadcast.ff](../examples/guide/broadcast.ff) of shapes `[3,1]` and `[2]` broadcast to `[3,2]`. The result is `[10,20,20,40,30,60]` in row-major order.

### Operator reference

| Syntax | Operation | Output shape |
|---|---|---|
| `x+y`, `x-y`, `x*y`, `x/y` | Elementwise addition, subtraction, multiplication and division | Broadcast shape |
| `a @ b` | Matrix product of `[M,K]` and `[K,N]` | `[M,N]` |
| `abs sqrt exp log sin cos tanh floor ceil relu sigmoid` | Unary. `log` is the natural logarithm. Angles use radians | Input shape |
| `min(x,y)`, `max(x,y)`, `clamp(x,lo,hi)` | Elementwise minimum, maximum and clamp. Clamp equals `min(max(x,lo),hi)` | Broadcast shape |
| Comparisons such as `x > y` and `where(c,x,y)` | Make a numeric mask and use it to select elements | Broadcast shape |
| `sum(x)`, `mean(x)`, `max(x)` | Global sum, mean and maximum | Scalar `[]` |
| `rowsum(x)`, `rowmean(x)`, `rowmax(x)` | Reduce the last axis. Requires at least one axis | Same rank, final axis of size 1 |
| `softmax(x)` | Subtract the row maximum, exponentiate and normalize along the last axis. Requires a nonscalar input | Input shape |
| `transpose(x)` | Swap the rows and columns of a matrix | `[M,N] → [N,M]` |
| `reshape(x,m,n,...)` | Preserve element count and row-major order | Requested shape |
| `arange(n)` | Generate floats from zero through `n-1` | `[n]` |
| `shift(x,dy,dx)` | Matrix element `(r,c)` reads `(r+dy,c+dx)`, clamped to the nearest edge | Input matrix shape |

[`predict.ff`](../examples/predict.ff) multiplies two matrices, adds the same bias to every row and produces two rows of probabilities.

```ff
x = [[1, 2, 3], [-1, 1, 0]]
w = [[1, 0], [0, 1], [1, -1]]
b = [1, 2]
softmax(relu(x @ w + b))
```

`x @ w` has shape `[2,2]`. Bias and activation produce `[[5,1],[0,3]]`, and softmax gives approximately `[[.982014,.017986],[.047426,.952574]]`. See [row normalization](../examples/normalize.ff), [edge detection](../examples/edges.ff) and [attention](../examples/attention.ff).

### Compute grammar

```text
program     = statement { separator statement }
statement   = name "=" "input" "(" [ dimensions ] ")"
            | [ name "=" ] expression
expression  = sum [ comparison sum ]
sum         = product { ("+" | "-") product }
product     = unary { ("*" | "/" | "@") unary }
unary       = "-" unary | primary
primary     = number | array | name | "(" expression ")"
            | name "(" [ expression { "," expression } ] ")"
comparison  = "<" | "<=" | ">" | ">=" | "==" | "!="
dimensions  = positive_integer { "," positive_integer }
array       = "[" item { "," item } [ "," ] "]"
item        = [ "-" ] number | array
```

`separator` means a top-level newline or semicolon. Parentheses enclose expressions only. The dimension and offset rules above apply to `input`, `arange`, `reshape` and `shift`.

## 2D pictures

Picture expressions run per pixel. `x,y` are in pixels with the top-left center at `(.5,.5)`. `u=x/width` increases to the right and `v=y/height` increases downward. A scalar produces opaque grayscale. A color produces straight-alpha RGBA8.

```ff
sky = mix(rgb8(26,42,92), rgb8(255,157,119), v)
sun = opacity(rgb8(255,238,161), circle(.62,.41,.13))
over(sun, sky)
```

See [sky.ff](../examples/guide/sky.ff). The center uses normalized coordinates and the radius is 13% of the canvas height. The second command reads the first image as `image` and converts it to grayscale. Pass the picture to `compile` to emit a full-screen vertex and fragment shader pair.

```sh
target/release/ffgpu run examples/guide/sky.ff --size 960x540 --aa 4 -o out/sky.png
target/release/ffgpu eval 'gray(image)' -i out/sky.png -o out/gray.png
target/release/ffgpu compile examples/guide/sky.ff --size 960x540 --aa 4 -t metal,opengl --cpp sky -o out/sky
```

![A gradient sky and an antialiased circle from the 2D program](sky.png)

| Task | Names and rules |
|---|---|
| Color channels | `rgb` and `rgba` normally take components in [0,1]. `rgb8` and `rgba8` divide by 255. Use `red`, `green`, `blue` and `alpha` to extract channels |
| Sampling | `image` and `image2` refer to input images. `sample(image,1-u,v)` flips horizontally. `shift(image,0,1)` reads the right neighbor |
| Color and compositing | `luma` returns luminance. `gray` and `invert` preserve alpha. `opacity(c,t)` scales alpha. `over(fg,bg)` places the foreground over the background |
| Shapes and filters | `circle` and `rect` return coverage. `blur`, `sharpen` and `edges` use a neighborhood. `noise(x,y)` generates smooth noise |
| Math | Use the elementwise unary functions above, `min`, `max`, `clamp` and `where`, plus `mix`, `smoothstep`, `length(a,b)` and `fract` |

Scalars in picture arithmetic affect all four channels, including alpha. To dim only RGB, use `rgba(red(c)*.5,green(c)*.5,blue(c)*.5,alpha(c))`. The host supplies the input textures. Inspect `inputs` with `check --json` to see which bindings survived optimization. See the [picture guide](rendering.en.md) for complete signatures and sampling rules.

## 3D scenes

A single `draw(sphere())` uses the default camera, lighting and depth buffer. This example adds a material, animates the vertices and computes rim lighting. The host supplies `time` in seconds.

```ff
camera([1,1,4], fov=36)
background(rgb8(18,23,34))
sun([1,2,3], power=3)
surface = material(rgb8(32,137,201), metal=.35, rough=.28)
vertex = position + normal * (.04 * sin(8*y + time))
rim = pow(1-saturate(dot(normal,view)),3)
fragment = shaded + rim * [.1,.3,.5]
draw(sphere(1,96), surface)
```

See [rim.ff](../examples/guide/rim.ff). Render directly or compile for a native host at the same size.

```sh
target/release/ffgpu run examples/guide/rim.ff --time .6 --size 640x360 -o out/rim.png --depth-raw out/rim.f32
target/release/ffgpu compile examples/guide/rim.ff --time .6 --size 640x360 -t all --cpp rim -o out/rim
```

![Vertex displacement and rim lighting at 0.6 seconds](rim.png)

### Scene commands and resources

| Entry point | Use |
|---|---|
| `camera(eye,target,fov,near,far,up,ortho)` | Right-handed coordinates with Y up. `fov` is the vertical field of view in degrees. A positive `ortho` specifies the orthographic view height |
| `background(color)`, `ambient(color)`, `depth(enabled)` | Scene clear color, ambient light and depth test. Use `true` and `false` for flags |
| `sun(direction,power,color)`, `point(at,power,color)` | Directional light points from the surface toward the light. A point light uses world coordinates. Up to eight direct lights |
| `sphere`, `cube`, `plane`, `torus`, `cylinder`, `cone`, `triangle` | Built-in meshes. `model("file.glb",fit=2)` accepts static OBJ, glTF and GLB. Use `fit=0` to keep the original size |
| `material(color,metal,rough,texture,emission,unlit,alpha,cutoff,blend,normal_map,orm)` | All fields are optional. Named arguments make texture and transparency settings explicit. Use compile-time constants for transforms and material settings |
| `draw(model,material,at,rotate,scale,vertex,fragment,normal,varying,discard,write_depth)` | Only the model is required. Scale, rotate about X, Y and Z in degrees, then translate. A color can replace a material |

### Vertex and fragment expressions

Top-level `vertex` and `fragment` bindings affect subsequent draws. Per-draw arguments of the same names override them. The compiler checks variables at the stage where each expression is used. Build vectors with `[x,y,z]`, `[uv,1]`, `vec2`, `vec3` and `vec4`. Select or reorder components with `.xy`, `.rgb` or `.a`.

| Stage | Values and results |
|---|---|
| Both | `position` and `x y z`, `uv` and `u v`, `color`, `eye`, `time`, `width`, `height` and `pi`. `normal` is local in the vertex stage and world-space in the fragment stage |
| Vertex | `vertex` returns a local three-vector or four-component clip coordinates. `project(p)` is vertex-only. `normal=` takes a local three-vector |
| Interpolation | `draw(...,varying=uv)` passes one to four components, zero-padded to four, with perspective-correct interpolation. Read `varying.xy` in the fragment stage |
| Fragment | Use `world view base alpha shaded depth varying` and `sample(uv)`. `fragment` returns grayscale, RGB or RGBA. Grayscale and RGB retain material alpha. Sampling requires a base color map |
| Visibility | A nonzero scalar `discard=` drops the fragment. `write_depth=` controls depth writes. Smaller values are nearer. The clear value is 1 |

Vectors support componentwise arithmetic and functions such as `dot`, `cross`, `normalize` and `reflect`. For the full function list and stage constraints, see the [scene guide](scene.en.md), [custom triangle](../examples/shaders.ff), [textured rim light](../examples/paint.ff) and [still life](../examples/studio.ff).

## Common errors

| Symptom | Diagnosis and fix |
|---|---|
| `Name ... is already defined` | `x = x + 1` rebinds a name. Use `next_x = x + 1` |
| `Unknown name` | Declare the input or pass matching data. Check case. Prefer `x = input(5)` for offline compilation |
| `inner dimensions do not match` | Check matrix shapes. `[2,3] @ [4,1]` is invalid. The right side must be `[3,N]` |
| Expected an image but got a number | Give a scalar expression `--kind render` or `--size` |
| Sampling or interpolation fails | Check the shader stage. Fragment `sample` needs a base color map. Reading `varying` requires a `varying=` argument on that draw |
| Large image allocation fails | Check device limits, internal raster size, readback buffers and available memory. Start with `--aa 1` to isolate the cause |

## Compilation and numerics

1. The [expression parser](../src/parser.rs) and [scene parser](../src/scene/parser.rs) build expression graphs and issue source diagnostics. A source file is limited to 4 MiB. The graph limit is 8,192 nodes for compute and pictures and 16,384 nodes for scenes. Both have maximum graph depth 128. Node limits are independent of image dimensions.
2. The [tensor graph](../src/ir.rs) infers shapes, shares expressions, folds constants and traces live nodes from the output. The [planner](../src/plan.rs) partitions work and assigns buffer slots. A stage can contain one matrix product, softmax or reduction core, with eligible input transforms and same-shape output transforms fused around it. Stages split at fusion or binding limits of seven read-only inputs and one writable output.
3. [Shader generation](../src/shader.rs) uses known shapes to handle matrix tails, workgroups and boundaries. Linear dispatches beyond 65,535 groups use a two-dimensional grid. Global reductions over 4,096 elements reduce chunks of up to 1,024 elements recursively. A mean divides by the original length once at the end.
4. The [backend](../src/backend.rs) validates WGSL with Naga and translates it for each target. Vulkan export separates workgroup array layouts from storage buffer layouts and preserves `ArrayStride` for storage. The runtime can [time candidates](performance.en.md) on the device. A static choice may differ from the fastest measured candidate.

Keep inputs and intermediate values finite. Avoid division by zero, square roots of negative values, logarithms of nonpositive values and exponential overflow. Beyond `2^24`, consecutive integers cannot all be represented exactly as `f32`. GPUs can fuse multiply-adds. Reduction order and math implementations can affect low bits. The CPU reference accumulates matrix dot products, sums and softmax exponential sums in `f64`, then converts each node result to `f32`.

For compute, `--verify` checks each element of each stage against `abs(actual - expected) <= 0.0002 + 0.0003 * abs(expected)` and rejects nonfinite results. Severe cancellation and comparisons near thresholds can exceed that tolerance. Pictures and scenes have separate [color and depth criteria](validation.en.md).

[Documentation](README.en.md) · [Backend compatibility](compatibility.en.md) · [Application integration](integration.en.md) · [Native code generation](native-code.en.md)
