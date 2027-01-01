# FFGPU

[English](README.md) · **简体中文** · [项目主页](https://jamyw7g.github.io/ffgpu/zh.html) · [在线试写](https://jamyw7g.github.io/ffgpu/zh.html#playground) · [文档目录](docs/README.zh.md) · [语言手册](docs/language.zh.md) · [后端兼容性](docs/compatibility.zh.md)

FFGPU 用同一种语言写张量算子、图片处理和 3D 渲染。**一份 `.ff` 源码有两种用法**。想直接拿到结果，调用运行时。已有图形引擎或计算框架，编译成目标平台的着色器和调用代码。

| 你想做什么 | 命令行 | 应用内接口 | 谁管理 GPU |
|---|---|---|---|
| [直接调用](docs/integration.zh.md) | `ffgpu run` | `gpu.run(program)`，重复调用用 `gpu.prepare(program)` | FFGPU 运行时 |
| [编译给已有工程](docs/native-code.zh.md) | `ffgpu compile -t all --cpp affine` | C++ 用 `program.export_cpp(...)`，Rust 用 `Export::new(...).with_cpp(...)`，WebGPU 用生成的 `program.mjs` | 你的应用 |

| 程序 | 核心表达式 | 直接调用的结果 |
|---|---|---|
| [算子](examples/affine.ff) | `relu(x * 2 + 1)` | 张量形状和元素 |
| [图片](examples/gradient.ff) | `rgb(u, v, 0.35)` | RGBA8 像素 |
| [3D](examples/ball.ff) | `draw(sphere(), rgb8(255, 114, 47))` | RGBA8 颜色和浮点深度 |

## 1. 在应用里直接调用

下面的 C++17 代码只需包含 [ffgpu.hpp](include/ffgpu.hpp) 并链接 `libffgpu`。一个 `Runtime` 可以执行多种程序。保留准备好的任务，换数据或相机后直接再次调用。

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

[可编译的 C++ 示例](examples/direct.cpp) · [C 接口](include/ffgpu.h) · [Rust 接口](docs/integration.zh.md#rust) · [如何编译和链接](docs/integration.zh.md#c-和-c)

源码版在项目根目录执行 `cargo build --release --locked`。二进制包可直接运行下面三条命令。Windows 把 `target/release/ffgpu` 换成 `.\target\release\ffgpu.exe`。PowerShell 中请用单引号括起 `'@examples/affine.json'`。

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu run examples/gradient.ff --size 640x360 -o out/gradient.png
target/release/ffgpu run examples/ball.ff --size 640x360 -o out/ball.png --depth-out out/depth.png
```

默认使用可用的 GPU，设备初始化失败时允许回退 CPU。`--device gpu` 要求成功打开 GPU。也可以指定 `metal`、`vulkan`、`d3d`、`opengl` 或 `cpu`。`--verify` 会对照 CPU 参考结果。直接执行一段源码可用 `ffgpu eval 'relu([-3, -1, 0, 2, 5] * 2 + 1)'`。

命令行默认使用英文。运行 `target/release/ffgpu --lang zh --help` 查看简体中文帮助。`--lang zh` 同样适用于各子命令的帮助和执行摘要。更多命令行和预览页的语言设置见[使用手册](docs/README.zh.md)。

## 2. 在构建时编译，交给原生 API

`compile` 不创建设备，省略 `-t` 时生成全部五个目标。加 `--cpp NAME` 可以生成直接调用原生 API 的 C++17 头文件。WebGPU 自动生成可导入的 JavaScript 模块。

```sh
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t opengl --cpp gradient -o out/gen/gradient
target/release/ffgpu compile examples/ball.ff --size 640x360 -t metal,opengl,webgpu --cpp ball -o out/gen/ball
```

例如，把生成的 `affine.metal.hpp` 编进一个 Metal 应用。下面的应用自己创建队列和缓冲区，调用 `ff_affine::metal::encode`，输出 `0 0 1 5 11`。它不链接 FFGPU，也无需在运行时解析 JSON。

```sh
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/affine examples/compiled/metal.mm \
  -framework Metal -framework Foundation -o target/compiled-metal
target/compiled-metal
```

[五个平台的编译命令和可运行示例](docs/native-code.zh.md)覆盖 [Metal 算子](examples/compiled/metal.mm)、[OpenGL 图片](examples/compiled/opengl.cpp)、[Vulkan 算子](examples/compiled/vulkan.cpp)、[D3D12 算子](examples/compiled/d3d12.cpp)、[Metal 三维场景](examples/compiled/scene.mm)、[OpenGL 三维场景](examples/compiled/scene_gl.mm) 和 [WebGPU 模块](docs/native-code.zh.md#webgpu)。

如果已有着色器加载器，可省略 `--cpp`，按 [`manifest.json`](docs/backends.zh.md) 读取着色器、资源和绑定。D3D12 默认输出 HLSL，加 `--dxc dxc` 同时生成 DXIL。只想安装编译器，可执行 `cargo build --release --locked --no-default-features --bin ffgpu --target-dir target/compiler`。

macOS 可用[独立宿主](examples/native/macos.mm)执行导出的文件。源码版先运行 `scripts/build-native`，二进制包已附带宿主。

```sh
target/ffgpu-native metal out/gen/affine --data @examples/affine.json
target/ffgpu-native opengl out/gen/gradient -o out/gl-gradient.png
target/ffgpu-native metal out/gen/ball -o out/metal-ball.png --depth-raw out/metal.f32
target/ffgpu-native opengl out/gen/ball -o out/gl-ball.png
```

`--device` 选择执行设备，`-t` 选择编译目标。导出能力不依赖本机能否运行目标 API。例如 macOS 的 OpenGL 4.1 可以绘图，计算着色器需要 OpenGL 4.3。Windows 版已交叉编译，尚未在 D3D12 驱动上实测。

[Metal](docs/backends.zh.md#metal) · [OpenGL](docs/backends.zh.md#opengl) · [Vulkan](docs/backends.zh.md#vulkan) · [D3D12](docs/backends.zh.md#direct3d-12) · [WebGPU](docs/backends.zh.md#webgpu) · [与手写原生代码的比较](docs/backends.zh.md#三种做法怎么选) · [Metal 性能实测](docs/backends.zh.md#metal-内核性能实测)

## 同一个程序，两个入口

[ball.ff](examples/ball.ff) 的有效代码只有一行。

```ff
draw(sphere(), rgb8(255, 114, 47))
```

同一个 `program` 对象既能直接运行，也能编译到文件或内存。

```cpp
ffgpu::Runtime gpu;
auto program = ffgpu::Program::load("examples/ball.ff", {640, 360});
auto frame = gpu.run(program);
program.export_cpp("ball", "metal,opengl", "out/demo");
auto shaders = program.emit("metal,vulkan");
```

[仅编译的 C++ 示例](examples/compile.cpp) 没有创建 `Runtime`。`emit` 和 `emit_cpp` 在内存中返回文件，`export_to` 和 `export_cpp` 写入目录。带 `_cpp` 的方法额外生成调用代码。

浏览器也能选择这两个入口。使用[浏览器 SDK](docs/integration.zh.md#webgpu) 时，直接调用用 `await gpu.run(source)`，离线生成用 `compiler.compile(source, {target:"metal"})`。只运行现成的 WebGPU 包时，部署包内的 `program.mjs` 即可省去编译器。`view` 是可选的预览工具。旧的 `render`、`scene` 和 `build` 命令保持兼容。

## 渲染 3D 场景

![静物场景，由 Metal 渲染](docs/studio.png)

`draw("models/vase.glb")` 会读取模型、材质和贴图，自动设置相机、光照与深度缓冲。[完整场景](examples/studio.ff)还包含自定义顶点和片元着色器。[抗锯齿与尺寸限制](docs/scene.zh.md#尺寸与抗锯齿)说明如何选择采样数。输出单边上限已提高到 16,384 像素。

```sh
target/release/ffgpu eval 'draw(sphere(), rgb8(255,114,47))' -o out/ball.png
target/release/ffgpu run examples/models/vase.glb -o out/vase.png
target/release/ffgpu view examples/models/vase.glb -o out/vase.html
target/release/ffgpu run examples/studio.ff --size 1440x864 --depth-out out/depth.png -o out/studio.png
target/release/ffgpu run examples/wave.ff --time .6 -o out/wave.png
target/release/ffgpu check examples/studio.ff
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-demo
```

macOS arm64 包在 `target/vulkan` 带有独立的 Vulkan Loader 与 MoltenVK。运行 `scripts/ffgpu-vulkan run examples/studio.ff --verify -o out/vk.png` 即可启用。Windows x64 包用 `scripts\check-d3d12.cmd` 运行驱动测试。两种包都提供 CLI、C 接口、示例与 WebGPU 预览。

需要动态效果时，写出顶点和片元表达式即可。把下面的程序保存为 `ripple.ff`，用 `target/release/ffgpu run ripple.ff --time 1 -o out/ripple.png` 运行。

```ff
water = material(rgb8(42, 146, 239), rough=.24)
wave = .12 * sin(5*x + 2*z - time*2)
vertex = position + [0, wave, 0]
fragment = shaded + .18 * varying.x
draw(plane(3, 96), water, varying=.5 + 4*wave)
```

`vertex` 返回三维坐标时自动投影，返回四维坐标时可直接控制裁剪空间。`varying` 把自定义数据从顶点插值到片元。`shaded` 提供内置光照结果。也可以只给一次 `draw` 指定着色器。

使用 `ffgpu view` 可将任意场景或模型打包成可单独打开的 WebGPU 网页，无需安装 Node.js。可以一次指定多个文件。

打开二进制包中的 `out/ffgpu-scene.html` 可查看六个场景、切换颜色、深度和线稿、复制源码并保存 PNG。有 WebGPU 时还可以旋转视角和播放动态效果。源码版运行 `node scripts/scene_preview.mjs` 生成预览。[三维与二维联用示例](examples/scene_filter.rs) 在同一份 GPU 命令中完成 3D 渲染和 2D 描边。详细语法、五后端资源绑定和性能见[3D 渲染指南](docs/scene.zh.md)。

## 生成和处理 PNG

| [程序化日落](examples/sunset.ff) | [玻璃球滤镜](examples/lens.ff) |
|---|---|
| ![日落](docs/sunset.png) | ![玻璃球](docs/lens.png) |

```sh
target/release/ffgpu run examples/sunset.ff --size 1920x1080 --aa 4 -o out/sunset.png
target/release/ffgpu run examples/lens.ff -i out/sunset.png --aa 4 -o out/lens.png
target/release/ffgpu eval 'blur(gray(image))' -i out/sunset.png -o out/mono.png
target/release/ffgpu check examples/lens.ff --size 1920x1080
target/release/ffgpu compile examples/lens.ff --size 1920x1080 --aa 4 -o out/lens-demo
```

`-i` 可以读取自己的 PNG、JPEG 或 WebP，最多两张。输出默认为首张输入图的尺寸。没有素材时，`u` 和 `v` 分别是从左到右、从上到下的归一化坐标，`rgb(u, v, 0.35)` 就能画出渐变。输出支持透明通道。

编译器生成全屏三角形的顶点和片元着色器。每帧只需一次绘制。`--verify` 逐像素对照 CPU，`ffgpu run ... --bench 21` 比较可用的采样方案并测量绘制时间。详见[选优规则与实测](docs/rendering.zh.md#自动选优与计时)。

有 Node.js 时运行 `node scripts/preview.mjs`，打开生成的 `out/ffgpu-render.html`，可以拖动分隔线查看五种效果、阅读源码并保存 PNG。macOS 包已附此文件。更换图片需要浏览器提供 WebGPU。

## 张量计算和五个后端

[examples/linear.ff](examples/linear.ff) 为离线编译声明了输入大小。把形状固定下来，编译器就能选择分块、判断对齐并消除部分边界分支。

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

| 目标 | 输出 | 本次验证范围 |
|---|---|---|
| `opengl` | GLSL 4.30 计算，4.10 图形 | 图形在 macOS OpenGL 4.1 执行，计算经 glslang 检查 |
| `vulkan` | SPIR-V 1.0 二进制，`.spv` | spirv-val 校验，MoltenVK 加载执行 |
| `d3d` | HLSL 2018，`.hlsl`，可选 `.dxil` | DXC 编译 DXIL，3D HLSL 另经 DXC 转 SPIR-V 执行，D3D12 驱动待测 |
| `metal` | MSL 2.2，`.metal` | 原生 Metal 编译、执行和数值对照 |
| `webgpu` | WGSL，`.wgsl` | Naga 校验，Dawn 与 Chrome 执行，在 Dawn 上调优 |

默认导出五个目标和一份 `manifest.json`。计算包记录每阶段的入口名、缓冲区绑定、形状、线程组大小、派发网格和 Metal 共享内存。图片包记录顶点与片元入口、纹理绑定及绘制参数。3D 包还包含索引网格、常量、贴图、相机、深度与混合状态。指定 `-t vulkan,metal` 可只生成需要的目标。运行时只用到所选后端。

```sh
target/release/ffgpu compile examples/linear.ff -t d3d --dxc dxc -o out/d3d
target/release/ffgpu compile examples/linear.ff -t webgpu --variants -o out/web
```

`--dxc` 接受 DXC 程序路径。`--variants` 把额外候选写入清单。离线 `compile` 使用静态估计，`bench --out` 导出本机实测选中的算子方案。生成的 C++ 代码使用选中的方案，换设备时应重新测量。

## 张量自动优化怎样工作

编译器折叠常量、删除未使用的计算，复用相同表达式和生命周期不重叠的缓冲区。逐元素运算可以和矩阵乘法的输出、归约的输入一起计算。大规模全局求和会分层执行。

原生运行默认使用 `--tune auto`。缓存未命中时，小任务直接使用静态方案，大任务比较候选。`bench` 默认重新测量并逐阶段对照 CPU。原生调优器先测量单个阶段，再交替测量整图的基础、静态和逐阶段优选方案，缓存通过校验且中位耗时最短的组合。搜索只覆盖当前实现提供的候选，设备负载、频率与输入分布都会影响结果。

在 Apple M4 Pro 上，同一轮整图对照中，512×512 的 f32 矩阵乘法从基础内核的 **869.12 µs** 降到 **82.27 µs**。两者均为 FFGPU 内核。这个尺寸上静态方案与最终选择相同。另一次独立复测中，Softmax 的缓存方案慢于基础方案。[完整数据与测量方法](docs/performance.zh.md) 列出全部八项结果、波动和局限。

## 更多示例

| 想做的事 | 程序 |
|---|---|
| 导入模型与材质 | [GLB](examples/vase.ff) · [glTF](examples/tiles.ff) · [OBJ 和 MTL](examples/boat.ff) |
| 3D 光照、深度与半透明 | [studio.ff](examples/studio.ff) · [depth.ff](examples/depth.ff) · [transparency.ff](examples/transparency.ff) |
| 自定义顶点和片元 | [wave.ff](examples/wave.ff) · [paint.ff](examples/paint.ff) · [shaders.ff](examples/shaders.ff) |
| 从 JSON 读取向量 | [affine.ff](examples/affine.ff) · [affine.json](examples/affine.json) |
| 直接运行小数组 | [hello.ff](examples/hello.ff) · [predict.ff](examples/predict.ff) |
| 向量融合与点积 | [map.ff](examples/map.ff) · [dot.ff](examples/dot.ff) |
| 二维数组的边缘检测 | [edges.ff](examples/edges.ff) |
| 程序化绘图 | [gradient.ff](examples/gradient.ff) · [sunset.ff](examples/sunset.ff) |
| 图片处理 | [mono.ff](examples/mono.ff) · [poster.ff](examples/poster.ff) · [ink.ff](examples/ink.ff) |
| 纹理采样、透明裁切和叠图 | [lens.ff](examples/lens.ff) · [portrait.ff](examples/portrait.ff) · [layers.ff](examples/layers.ff) |
| 矩阵乘法与激活 | [gemm.ff](examples/gemm.ff) · [linear.ff](examples/linear.ff) |
| 按行归一化 | [normalize.ff](examples/normalize.ff) · [softmax.ff](examples/softmax.ff) |
| 单头注意力 | [attention.ff](examples/attention.ff) |

## 范围与接入

当前支持连续、行优先、固定形状的 `f32` 张量，最多六维，单张量最多 128 MiB。`@` 只接受二维矩阵。图片模式支持 2D 画布、纹理采样、RGBA8 输出和自动生成的顶点与片元阶段。3D 模式支持静态网格、金属度与粗糙度材质、光源、深度、透明合成和自定义着色器。当前使用一套 UV，尚未支持骨骼动画、自动阴影贴图、用户线程同步、动态张量形状、混合精度和自动微分。

- [语言与编译器设计](docs/language.zh.md) 包含语法、形状规则、融合边界和数值约定。
- [直接调用](docs/integration.zh.md) 给出 C、C++、Rust 和 JavaScript 的接入方法。
- [生成原生代码](docs/native-code.zh.md) 和 [独立加载着色器](docs/backends.zh.md) 给出五种图形 API 的用法。
- [测试与复现](docs/validation.zh.md) 给出无 GPU 测试、设备测试和外部工具链验证步骤。
