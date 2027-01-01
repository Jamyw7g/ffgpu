# 把 FFGPU 接到应用里

[English](integration.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

将 `.ff` 读为 `Program` 后，应用可以把它交给 `Runtime` 执行，或者调用 `export` 导出给自己的原生渲染器或计算框架。两条路径共享语言、形状推导、模型加载、优化、尺寸和抗锯齿规则。两种操作互相独立。

| 步骤 | C++17 | Rust |
|---|---|---|
| 加载文件 | `ffgpu::Program::load(path)` | `Program::load(path)?` |
| 编译字符串 | `ffgpu::Program::compile(source)` | `Program::compile(source)?` |
| 直接运行 | `gpu.run(p, inputs)` | `gpu.run(&p, inputs)?` |
| 重复运行 | `auto job = gpu.prepare(p, inputs)` | `let mut job = gpu.prepare(&p, inputs)?` |
| 离线导出 | `p.export_to("metal,vulkan", dir)` | `p.export(dir, &[Target::Metal, Target::Vulkan])?` |
| 生成原生调用 | `p.export_cpp("affine", "all", dir)` | `Export::new(&Target::ALL).with_cpp("affine").write(&p, dir)?` |

`Program` 不包含设备。可以在构建机上编译并导出五种目标，无需打开任何 GPU。`Runtime` 负责设备，`Job` 或 `Executable` 保留准备好的管线、显存和调度方案。应用通常创建一次运行时，每个程序准备一次，每帧复用任务。需要读取数值或像素时调用 `run`。需要把资源放入已有图形管线时，可用[生成的调用代码](native-code.zh.md)、[原生着色器与清单](backends.zh.md)或 [Rust 纹理接口](scene.zh.md#直接把-3d-输出传给-2d-滤镜)。

## 输入与输出

- 算子接受具名、连续、行优先的 `f32` 张量。离线编译推荐在文件内写 `x = input(5)`。内联表达式也可从传入数据推导形状。标量是秩为零的张量。结果包含形状和一维数值数组。
- 图片程序接受零到两张 RGBA8 图像，输出自上而下的 RGBA8。直接从图像加载时默认跟随第一张图的尺寸。离线编译时用 `--size` 固定输出大小，输入图像由宿主提供。无指定尺寸时默认 1280×720。
- 场景通过 `draw(...)` 识别，文件里的模型和贴图相对源码文件解析。结果包含 RGBA8 颜色和 `width * height` 个 `f32` 深度值。`set_time` 和 `set_camera` 复用已有几何与管线。
- 自动识别只检查语法标记，不依赖文件名中的关键字。`x`、`y` 没有声明也没传入张量时表示像素坐标。对于 `0.5` 这类既能当标量又能当整幅灰度图的表达式，默认计算标量。指定 `--kind render` 或给出尺寸即可生成图片。C++ 用 `{640, 360, 1, "render"}`，Rust 用 `Compiler.kind`。图形采样规则见[抗锯齿](scene.zh.md#尺寸与抗锯齿)。
- 更新数据时形状、图像数量和输入尺寸保持固定。尺寸变化后重新准备。默认 `auto` 只允许在设备初始化失败时退回 CPU。明确指定设备后失败会返回错误。

## 命令行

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

`run` 从文件读取，`eval` 从字符串读取。`--data '{"x":[1,2]}'` 或 `--data @input.json` 提供张量，`--demo` 生成固定种子的样本。`--full` 打印全部元素，默认最多 16 项。图形输出用 `-o` 指定 PNG。设备信息和调优过程写到标准错误，程序结果写到标准输出。

`--device gpu` 要求有 GPU，`--device cpu` 强制使用参考实现。`--verify` 或 `bench` 要求有 GPU。macOS 自动使用 Metal。使用 Vulkan 需配置 Vulkan Loader、MoltenVK 并构建 `--features moltenvk`，二进制包可用 `scripts/ffgpu-vulkan run`。原生 CLI 的 `--device` 和编译器的 `-t` 含义不同，WebGPU 由 JavaScript 创建设备。`--cache DIR` 指定原生调优缓存目录，`--no-cache` 禁用缓存读写。`bench --out DIR -t metal --cpp linear` 可将实测选中的算子方案生成 Metal 头文件。`--cpp` 只适用于至少含一个原生 C++ 目标的导出。只需 WebGPU 时用 `-t webgpu`。

## C 和 C++

`cargo build --release --locked` 会生成动态库与 CLI。C++ 只需 [ffgpu.hpp](../include/ffgpu.hpp) 和 [ffgpu.h](../include/ffgpu.h)。运行[完整示例](../examples/direct.cpp)验证同一个进程中的算子、3D 渲染、滤镜和离线编译。

```sh
clang++ -std=c++17 -Iinclude examples/direct.cpp -Ltarget/release -lffgpu -Wl,-rpath,"$PWD/target/release" -o target/direct
target/direct auto all
target/direct cpu
```

macOS 可将链接参数换成 `-Wl,-rpath,@executable_path/release` 以便整体移动目录。Windows 在 Visual Studio 开发者终端中链接导入库，并让应用与 `ffgpu.dll` 同目录。

```bat
cl /std:c++17 /EHsc /Iinclude examples\direct.cpp target\release\ffgpu.lib /Fe:target\release\direct.exe
target\release\direct.exe auto all
```

一次调用可以直接传入表达式。`eval` 接收源码，`run` 接收已编译的 `Program`。下面三个结果都在内存里。

```cpp
ffgpu::Runtime gpu;
auto y = gpu.eval("relu(x * 2 + 1)", {}, {{"x", {-1, 2, 5}}});
auto pixels = gpu.eval("rgb(u, v, 0.35)", {640, 360});
auto frame = gpu.eval("draw(sphere())", {640, 360});
```

两个字段 `{"x", {1, 2, 3, 4}}` 表示一个长度为 4 的向量。三个字段 `{"x", {2, 2}, {1, 2, 3, 4}}` 把相同数据解释为 2×2 的矩阵。仅声明形状可传 `{"x", {2, 2}, {}}`，运行时再给出实际数值。

下面把一个按输入形状编译的算子重复调用两次。也可以将 `program` 交给第二个运行时。`export_to` 支持逗号分隔的目标或 `"all"`。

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

处理内存中的像素不需要临时图片。输入为紧密排列的 RGBA8 字节。`prepare_source` 返回后即可释放输入内存。`upload` 用于更新下一帧。

```cpp
std::vector<uint8_t> pixels(640 * 360 * 4, 255);
FFImage input{640, 360, pixels.data(), pixels.size()};
auto filter = gpu.prepare_source("gray(image)", {}, ffgpu::Inputs::pictures({input}));
auto image = filter.run();
pixels[0] = 0;
filter.upload({input});
auto updated = filter.run();
```

`job.run()` 返回的 `Result` 拥有结果内存。后续调用不会覆盖旧结果。指针 `a->values`、`image->rgba`、`frame->depth` 和 `image.image()` 返回的视图随所属结果析构失效。C++ 用异常报告失败，C 接口返回空指针或 `-1`。失败时立即读取当前线程的 `ffgpu_error()`。同一任务在创建线程上串行使用。

C 接口将两个流程分别映射到 `ffgpu_compile → ffgpu_prepare → ffgpu_job_run` 和 `ffgpu_compile → ffgpu_export`。`FFSource` 先清零，只指定 `file` 或 `source` 之一。创建运行时用 `ffgpu_runtime_create("auto")`，准备任务时传入张量或图像。任务持有执行资源，准备成功后可释放模块和运行时。每次调用返回的 `FFResult` 需单独释放，最后再释放任务。完整签名见 [ffgpu.h](../include/ffgpu.h)。

### 连续渲染和后处理

`filter` 接受一个单输入的图片表达式并沿用当前输出尺寸。`then` 接受编译过的单输入图片程序，支持改变输出尺寸。可以连续追加。更新相机、时间和输入图片仍作用于原始任务。最终 `run` 返回最后一张图片。若需要深度，先对未追加滤镜的场景调用 `run`。在 GPU 上中间颜色直接作为下一遍绘制的输入纹理。

```cpp
auto scene = gpu.load("examples/ball.ff", {1280, 720, 4});
auto ink = ffgpu::Program::load("examples/ink.ff", {640, 360});
scene.filter("gray(image)").then(ink);
scene.set_camera({1, 1, 3}, {0, 0, 0});
auto result = scene.run(); // 640 x 360 RGBA8
```

### 在构建工具里只用编译器

[compile.cpp](../examples/compile.cpp) 可以直接在内存中取出清单以及着色器字节。`package.text("manifest.json")` 返回 UTF-8 文本视图。用清单的 `file` 字段调用 `package.file(name)` 就能得到 `data` 和 `size`，这两个字段同样适用于二进制 SPIR-V。引用的数据在 `package` 销毁前有效。`program.export_to` 则将相同的资源写入磁盘，还可额外调用 DXC。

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

已有原生管线可以直接使用 `program.emit("metal,vulkan")` 取得着色器。调用 `program.export_cpp("affine", "all", "out/gen/affine", false, "dxc")` 则能同时把 C++ 头文件和 DXIL 写入目录。C 接口对应 `ffgpu_emit_cpp` 和 `ffgpu_export_cpp`。头文件的使用见[原生代码](native-code.zh.md)。

常规动态库提供全部接口。构建机可只构建编译器和 CLI，不链接 wgpu，也不需要 GPU 驱动。下方独立目录里的 `ffgpu` 只提供 `check` 和 `compile`，动态库导出 10 个编译和包管理函数。定义 `FFGPU_COMPILER_ONLY` 可隐藏运行时声明。

```sh
cargo build --release --locked --lib --bin ffgpu --no-default-features --target-dir target/compiler
target/compiler/release/ffgpu compile examples/ball.ff -t metal,opengl --cpp ball -o out/ball-only
clang++ -std=c++17 -DFFGPU_COMPILER_ONLY -Iinclude examples/compile.cpp -Ltarget/compiler/release -lffgpu -Wl,-rpath,"$PWD/target/compiler/release" -o target/compile-only
target/compile-only examples/affine.ff metal,vulkan
target/compile-only examples/ball.ff all out/ball-package ball
```


## Rust

一次调用可以写 `gpu.eval("relu(x*2+1)", Inputs::vector("x", [-1., 2., 5.]))?`。对于未声明的一维输入，`eval` 和 `load` 依据元素个数推断长度。更高维的输入在源码中用 `x = input(2, 2)` 声明，或者在 `Compiler.shapes` 中指定。

运行 `cargo run --release --example direct` 查看[完整示例](../examples/direct.rs)。其他 Rust 项目可以用 Cargo 的本地路径依赖引入本仓库。下面的例子使用同一个运行时执行算子和渲染，并把同一份算子程序导出给 Metal 与 Vulkan。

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

`Compiler { size: Some([640, 360]), ..Default::default() }.load(path)?` 可指定尺寸。`compiler.compile_with_assets(source, &files)?` 通过 `AssetMap` 在内存中读取模型和贴图，`op.emit(&Target::ALL)?` 返回包括 `manifest` 和 `files` 的内存包。`job.filter("gray(image)")?` 追加后处理，`job.benchmark(21)?` 计时包含所有 GPU 绘制和滤镜。需要检查调优结果时用 `job.reports()`。需要手动控制提交或 GPU 计时时，可用底层的 [Session](../examples/session.rs)、[RenderSession](rendering.zh.md#rust) 和 [SceneSession](scene.zh.md#rust)。原有的 C 接口 `FFProgram`、`FFRenderer` 和 `FFScene` 保留兼容。

## WebGPU

### 在浏览器中直接运行源码

`Runtime.create()` 在浏览器中加载 WebAssembly 编译器，并自动申请 WebGPU 设备。它也能接收应用已有的 `device`，这种情况下 `destroy()` 把设备的释放留给调用者。可以用同一份 `.ff` 源码写算子、绘图、加载场景。WebAssembly 使用的是上文同一个 Rust 编译器，编译阶段无需 WebGPU，执行需要支持 WebGPU 的浏览器和安全上下文。

二进制包已经提供 `out/browser/`。源码版用以下命令构建。将该目录里的 `ffgpu.wasm` 和四个 ES 模块一起部署。

```sh
rustup target add wasm32-unknown-unknown
scripts/build-browser
python3 -m http.server 8000 --bind 127.0.0.1
```

在项目根目录启动服务器后，可以在 `http://127.0.0.1:8000/` 的开发者控制台执行 `await import("/examples/direct.mjs")`。该[完整示例](../examples/direct.mjs)会打印编译结果、张量和像素。应用自己的 ES 模块可以如下编写。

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

`gpu.run` 适合一次调用。例如 `await gpu.run("relu(x*2+1)", {x: new Float32Array([-1,2,5])})`。传入的数组自动推断为一维，显式 `input(...)` 或 `shapes` 仍按声明解释。需要连续运行时，先用 `await gpu.prepare(source, options)` 或 `await gpu.load(url, options)` 保留任务。`op.run({x:new Float32Array(...)})` 接受具名张量，`picture.run({image})` 接受 `{width,height,data}` 或可采样的 RGBA8 纹理。`draw()` 返回 GPU 纹理，配合 `filter.draw({image:scene.draw()})` 无需把中间图传回 CPU。用完调用 `job.destroy()`。高级接口为算子和场景自动生成可用变体，`variants:false` 可只用静态方案。

加载含外部资源的场景时，应用传入 `assets`。键与源码中使用的相对路径一致。模型依赖的 MTL、纹理和二进制文件同样放入这个映射，编译器只读取调用方提供的资源。

```js
const data = await (await fetch("./examples/models/vase.glb")).arrayBuffer();
const vase = await gpu.load("./examples/vase.ff", {
  size:[640,360], assets:{"models/vase.glb":data}
});
try { console.log((await vase.run()).width); }
finally { vase.destroy(); }
```

### 只使用浏览器编译器

下面不创建 GPU 设备。`files` 是 `Map<string,Uint8Array>`，支持把内容直接传入资源系统，或者保存到发行目录。编译目标可以是字符串、数组或 `"all"`。WebAssembly 导出 D3D 目标时生成 HLSL，编译 DXIL 另用原生 DXC。编译是同步操作，较大的场景可在 Worker 中处理。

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

如果包里包含 WebGPU 目标，`await gpu.prepare(program)` 可以直接使用上面的编译结果。Node.js 可用 `Compiler.create({readBytes:readFile})` 注入本地读取器。传入 `Runtime.create({compiler, device})` 时，WebGPU 对象和常量应由宿主提供。参见 [测试](../tests/browser.mjs)。

### 只部署已编译的 WebGPU 包


导出 WebGPU 时，编译器会同时生成 `program.mjs`。把整个目录随应用部署，使用安全上下文提供这些文件。浏览器直接调用生成的模块，无需安装 Rust、FFGPU 动态库或复制仓库里的 `runtime/`。模块读取的是已编译的程序和资源。下面的命令和代码共用 `out/web-only`。二进制包已在 `out/direct` 放好三份程序，也可以跳过编译并改用该目录。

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

默认读取器使用 `fetch`，也可提供 `load(device, url => readFile(url))`。参阅[无窗口测试](../tests/modules.mjs)。`--variants` 可为张量和场景导出候选供设备选择，图片程序使用单个融合的片元着色器。调优结果受设备负载和驱动影响，无法保证任意硬件上的全局最优。

## 原生 API 的加载规则

图形包见 [2D 顶点、片元和纹理](rendering.zh.md#五目标编译) 与 [3D 网格、材质、深度和抗锯齿](scene.zh.md#编译到五个后端)。下文是张量程序的资源约定。完整的原生加载程序见 [examples/native](../examples/native)。


`manifest.json` 的 `slot_bytes` 给出每个物理槽位的容量。按 `inputs` 预填数据，`name` 表示外部输入，`values` 表示源代码内的数组字面量。按 `stages` 顺序执行，每阶段使用 `bindings` 中指定的 `slot`、`binding`、`bytes` 和读写权限。多个阶段可能复用槽位。自定义宿主需要保证前一阶段的写入对后续读取可见，并在读回前等待执行完成。

`dispatch` 是三维工作组数量，`workgroup` 是每组的三维线程数。`shaders` 按 `target` 列出文件和入口，入口名可能经过转义。备选方案与默认方案共用同一组输入和输出，每个备选方案都有自己的网格、线程组和着色器。没有计算的恒等程序可以直接引用输入槽位，此时阶段列表为空。

| 目标 | 绑定与执行约定 |
|---|---|
| OpenGL | 4.3 计算着色器。以 `binding` 作为 SSBO 绑定点。相邻依赖派发间使用适当的存储缓冲区内存屏障 |
| Vulkan | 描述符集 0，类型为存储缓冲区。使用支持 StorageBuffer 存储类的设备，建议 Vulkan 1.1 及以上 |
| D3D12 | 使用原始缓冲区。输入为 `tN`，输出为 `uN`，N 是 `binding`，空间为 0。DXC 参数 `-T cs_6_0 -HV 2018 -E ENTRY -O3`。`binary` 存在时指向已编译 DXIL |
| Metal | `setBuffer` 的索引为 `binding`。按 `metal_threadgroup_bytes` 数组顺序为各索引调用 `setThreadgroupMemoryLength`，从 `shaders` 读取实际入口 |
| WebGPU | 绑定组 0，输入为 `read-only-storage`，输出为 `storage`。可使用管线自动布局 |

只加载受信任的源码和导出包。运行时没有提供用于隔离不可信 GPU 程序的沙盒。
