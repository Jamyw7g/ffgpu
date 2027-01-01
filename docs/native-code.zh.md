# 把 .ff 编译进原生工程

[English](native-code.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

应用已有 Metal、OpenGL、Vulkan、D3D12 或 WebGPU 设备时，可以在构建阶段把 `.ff` 编译成目标着色器及配套调用代码。部署后由应用分配资源、缓存管线、提交命令和控制同步。**运行时无需链接 FFGPU**。如果只需要张量、像素或深度，直接用 [`gpu.run`](integration.zh.md) 更简单。

## 同一段程序

[affine.ff](../examples/affine.ff) 接收五个浮点数。

```ff
x = input(5)
relu(x * 2 + 1)
```

直接执行时，输入 `[-3, -1, 0, 2, 5]` 得到 `[0, 0, 1, 5, 11]`。编译时只需要输入形状，应用可以给每次派发传不同的值。

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

源码版先运行 `cargo build --locked --release`。构建机只需离线编译时，使用下面两行即可。此版本只有 `check` 和 `compile`，不加载图形运行时。后文所有 `compile` 命令都可以使用它。

```sh
cargo build --locked --release --no-default-features --bin ffgpu --target-dir target/compiler
target/compiler/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

**使用预编译包**时，在解压根目录创建 `target` 目录，跳过生成代码的命令。将下文的 `out/gen/affine`、`out/gen/gradient`、`out/gen/studio` 分别替换成 `out/direct/affine`、`out/direct/gradient`、`out/studio-shaders`。Windows 也可以直接使用 `out\direct\affine`，其中已嵌入 DXIL。

| 目标 | 编译器输出的着色器 | 对应的调用入口 |
|---|---|---|
| [Metal](#metal) | MSL 源码 | `affine.metal.hpp` 中的 `ff_affine::metal::encode` |
| [OpenGL](#opengl) | GLSL，计算为 4.30，图形为 4.10 | `affine.opengl.hpp` 中的 `ff_affine::opengl::encode` |
| [Vulkan](#vulkan) | SPIR-V 二进制 | `affine.vulkan.hpp` 中的 `ff_affine::vulkan::encode` |
| [D3D12](#d3d12) | HLSL 2018，可选 DXIL | `affine.d3d.hpp` 中的 `ff_affine::d3d::encode` |
| [WebGPU](#webgpu) | WGSL 源码 | `program.mjs` 导出的 `load(device)` |

`--cpp NAME` 为选中的原生目标生成 C++17 头文件，名称长度为 1 到 80 个字符，以英文字母开头，可含英文字母、数字和单个下划线。不同程序使用不同名字，可在同一编译单元中包含多个头文件。`manifest.json` 的 `cpp.namespace` 和 `cpp.headers` 记录名称与文件。只指定 `-t webgpu` 时省略 `--cpp`，编译器会自动生成 ES 模块。

### 哪些文件需要带到运行环境

- **生成的 C++ 代码**把入口、绑定、调度参数和着色器嵌入头文件。算子不需要额外文件。图片需要应用提供输入纹理。场景还需要 [网格、贴图和常量](#3d-场景)。修改源程序后，重新生成并编译宿主。
- **现有着色器加载器**可以省略 `--cpp`，通过 [清单和着色器文件](backends.zh.md) 创建管线。使用各自的代码或工具链编译 MSL、GLSL 和 HLSL。FFGPU 能直接生成 SPIR-V，装有 DXC 时也能直接生成 DXIL。
- **WebGPU** 随应用部署导出目录中的 `program.mjs`、清单、WGSL 和资源。仅导出 WebGPU 可避免包含其他目标的文件。

## Metal

[完整的 Objective-C++ 算子](../examples/compiled/metal.mm)使用系统 Metal 和 Foundation。macOS 在项目根目录执行以下命令。

也可以在[在线试写](https://jamyw7g.github.io/ffgpu/zh.html#playground)中选择默认算子和 Metal，点击编译并下载 ZIP。把 `affine.metal.hpp` 等文件解压到 `out/gen/metal/`，用 `mkdir -p target` 准备输出目录，从下方的 `clang++` 命令开始执行。无需安装 Rust。

```sh
target/release/ffgpu compile examples/affine.ff -t metal --cpp affine -o out/gen/metal
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/metal examples/compiled/metal.mm \
  -framework Metal -framework Foundation -o target/compiled-metal
target/compiled-metal
```

也可以把 `-Iout/gen/metal` 换成 `-Iout/gen/affine` 或预编译包中的 `-Iout/direct/affine`。输出为 `0 0 1 5 11`。下面是放进现有编码器的完整函数。调用前按 `slot_bytes` 分配缓冲，写入 `inputs[0].slot` 对应的缓冲，并在初始化阶段调用 `make_pipelines`。

```cpp
#import "affine.metal.hpp"
namespace op = ff_affine::metal;

void encode_affine(id<MTLComputeCommandEncoder> encoder,
                   const op::Pipelines& pipelines, const op::Buffers& buffers) {
    op::encode(encoder, pipelines, buffers);
}
```

输出位于 `buffers[op::output_slot]`。可以继续让下一个算子使用它。只有 CPU 要读取结果时才需等命令完成，独立示例为打印结果执行了等待。默认使用串行计算编码器与跟踪依赖的资源。`encode` 按每个内核设置管线、缓冲区、动态线程组内存和派发大小。生成的辅助函数编译内嵌 MSL，应用也可以自行缓存已创建的管线。

## OpenGL

[完整图片示例](../examples/compiled/opengl.cpp) 用 CGL 创建 macOS OpenGL 4.1 上下文，绘制一张 [渐变图](../examples/gradient.ff)。窗口系统和上下文属于宿主。移植到其他平台时，在生成的头文件之前包含自己的 GL 加载器，并在当前线程绑定上下文。

```sh
target/release/ffgpu compile examples/gradient.ff --size 640x360 -t opengl --cpp gradient -o out/gen/gradient
clang++ -O2 -std=c++17 -Iout/gen/gradient examples/compiled/opengl.cpp \
  -framework OpenGL -o target/compiled-opengl
target/compiled-opengl
```

示例打印 `640 x 360, first pixel 0 0 89 255`。在现有绘制循环中，先创建一次 `auto program = ff_gradient::opengl::make_program(ff_gradient::opengl::picture)`。绑定输出尺寸的 RGBA8 帧缓冲，传入一个空 VAO，然后调用 `ff_gradient::opengl::encode(program, vao, {})`。带输入的滤镜把最后一个参数换成纹理数组，按 `inputs` 的顺序传入。生成的函数会设置绘制所需的 GL 状态，后续绘制按应用需要恢复。

**计算着色器需要 OpenGL 4.3**。macOS 的系统 OpenGL 4.1 能执行图片和 3D，算子可使用 Metal 或 Vulkan。以下函数供已有 OpenGL 4.3 上下文和函数加载器的项目使用。初始化时为每个 `kernels[i]` 调用 `make_program`，用 `slot_bytes` 指定的字节数分配 SSBO。

```cpp
#include "affine.opengl.hpp"
namespace op = ff_affine::opengl;

void run_affine(const op::Pipelines& programs, const op::Buffers& buffers) {
    op::encode(programs, buffers);
}
```

生成代码按阶段绑定 SSBO、调用 `glDispatchCompute` 并插入存储和缓冲区更新屏障。若下游以其他用途使用输出，按下一种访问方式补充相应的屏障。

## Vulkan

在[在线试写](https://jamyw7g.github.io/ffgpu/zh.html#playground)中将默认算子编译为 Vulkan，把 ZIP 的内容解压到 `out/gen/affine/`，即可使用下方的示例。头文件名为 `affine.vulkan.hpp`，其中已嵌入 SPIR-V。请先创建 `target` 输出目录。

[完整 Vulkan 示例](../examples/compiled/vulkan.cpp) 使用 Vulkan-Hpp 创建设备和资源，生成的头文件本身只依赖 Vulkan C 头文件。示例要求 Vulkan 1.1 和可用的计算队列。设置 `VULKAN_SDK` 指向包含 `include` 和 `lib` 的目录。系统已能找到 Vulkan 头文件和库时，可以省去这两个搜索路径和 `rpath`。

```sh
clang++ -O2 -std=c++17 -Iout/gen/affine -I"$VULKAN_SDK/include" examples/compiled/vulkan.cpp \
  -L"$VULKAN_SDK/lib" -lvulkan -Wl,-rpath,"$VULKAN_SDK/lib" -o target/compiled-vulkan
target/compiled-vulkan
```

macOS 需要可用的 Vulkan Loader 和 MoltenVK。macOS arm64 包提供了已编译的例子和运行库，直接运行 `scripts/ffgpu-vulkan compiled`。输出同样为 `0 0 1 5 11`。

每个内核对应一个管线、布局和描述符集。`shader.code` 是对齐的 SPIR-V，`shader.bytes` 是字节数，`shader.entry` 是入口。创建或替换缓冲时调用 `ff_affine::vulkan::update(device, pipelines, buffers)`，录制时调用 `ff_affine::vulkan::encode(cmd, pipelines)`。代码处理内核之间的依赖，应用负责前序上传、后续读取、跨队列同步以及图像布局切换。

## D3D12

[完整 D3D12 示例](../examples/compiled/d3d12.cpp)直接使用 DXIL。在 Visual Studio x64 开发者命令提示符中运行。自行导出时需要把 `dxc.exe` 加入 `PATH`。

```bat
target\release\ffgpu.exe compile examples\affine.ff -t d3d --cpp affine --dxc dxc -o out\gen\d3d
scripts\build-native.cmd --compiled out\gen\d3d
target\release\compiled-d3d12.exe
target\release\compiled-d3d12.exe --warp
```

使用预编译头文件时直接运行 `scripts\build-native.cmd --compiled`。Windows x64 包也附有可执行文件。示例需要 Shader Model 6.0，`--warp` 选择软件设备。

每个内核可用 `root_parameter` 创建根描述符，按绑定顺序提供 SRV 和 UAV。将当前资源状态传入 `encode(list, pipelines, buffers, states)`，函数会记录转换、UAV 屏障和派发，并更新 `states`。省略 `--dxc` 时，头文件提供 HLSL 和目标配置，宿主需自行编译。示例在编译期检查是否已有 DXIL，避免误用。已完成交叉链接和 DXC 校验，D3D12 与 WARP 尚未在 Windows 上实跑。

## WebGPU

```sh
target/release/ffgpu compile examples/affine.ff -t webgpu -o out/gen/web
python3 -m http.server 8000 --bind 127.0.0.1
```

在支持 WebGPU 的浏览器中打开 `http://127.0.0.1:8000/`，在开发者控制台运行下面的代码。使用预编译包时把路径改成 `./out/direct/affine/program.mjs`。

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

已有 `GPUDevice` 时直接传入 `load(device)`，在应用退出时统一释放设备。Node 或虚拟文件系统可传 `load(device, readBytes)`，其中读取器接收 URL，异步返回字节。见 [三种程序的模块测试](../tests/modules.mjs)。要在浏览器里直接执行 `.ff`，使用 [WebAssembly SDK](integration.zh.md#webgpu)。

## 3D 场景

[Metal 场景](../examples/compiled/scene.mm)和 [OpenGL 场景](../examples/compiled/scene_gl.mm)把 [studio.ff](../examples/studio.ff) 的网格、常量和材质纹理上传到已有设备，创建颜色与深度附件并完成抗锯齿合成。两个应用使用同一套二进制资源，分别输出一张 PNG 和一份逐行排列的小端 `f32` 深度文件。

```sh
target/release/ffgpu compile examples/studio.ff -t metal,opengl --cpp studio --size 1280x768 --aa 4 -o out/gen/studio
clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/studio examples/compiled/scene.mm \
  -framework Metal -framework Foundation -framework ImageIO -framework CoreGraphics -o target/compiled-scene
target/compiled-scene out/gen/studio out/studio-native.png out/studio-native.f32

clang++ -O2 -std=c++17 -fobjc-arc -Iout/gen/studio examples/compiled/scene_gl.mm \
  -framework OpenGL -framework Foundation -framework ImageIO -framework CoreGraphics -o target/compiled-scene-gl
target/compiled-scene-gl out/gen/studio out/studio-gl.png out/studio-gl.f32
```

本例执行 9 次索引绘制，内部附件为 2560×1536，最终输出为 1280×768。宿主需要部署 `*.vertices`、`*.indices`、`*.uniform`、`*.rgba` 四类资源。每种原生目标的头文件都包含以下信息。

1. `programs` 包含顶点与片元着色器，也包括用户写的自定义着色器。`attributes` 和 `vertex_stride` 定义顶点布局，索引为 32 位无符号整数。
2. `meshes`、`textures`、`draws` 标明文件、尺寸和绘制顺序。按 `draws` 依次设置相应管线和资源，调用 `encode_draw`。保留透明物体的顺序以及每次绘制的 `blend`、`depth_write` 状态。
3. 先按 `raster_width`、`raster_height` 分配 RGBA8 和 Depth32Float。`needs_resolve` 为真时，转入输出尺寸的第二个绘制阶段，调用 `encode_resolve` 平均颜色并保留最近深度。单采样和多采样复用同一段宿主代码。
4. 交互场景应复用管线和网格，按帧更新常量。头文件中 `uniform_offsets::time`、`uniform_offsets::model` 和 `uniform_offsets::view_projection` 是相对每次绘制常量起点的字节偏移。完整布局和纹理绑定见 [3D 资源布局](scene.zh.md)。示例为保存文件才读回结果，实时渲染可直接使用 GPU 纹理。

## 调优与验证

```sh
target/release/ffgpu bench examples/linear.ff --device metal --samples 11 -t metal --cpp linear -o out/tuned
```

编译器离线选择静态方案。`bench` 在设备上验证不同算子候选，按实测结果生成主方案。不同芯片、形状和驱动可能有不同选择。`--variants` 将可用备选写入清单，生成的 C++ 头文件使用主方案，避免在应用启动时重复搜索。

- 算子的 `slot_bytes` 是每个槽位需要的字节数。`inputs` 中若 `literal` 非空，从该地址复制 `count` 个 `float`，其他输入按 `name` 由调用者提供。`output_shape`、`output_slot` 和 `output_bytes` 描述结果，别假设输出总是最后一个缓冲。
- macOS 在根目录执行 [`scripts/check-compiled`](../scripts/check-compiled) 重新生成头文件、编译和运行原生样例。配置了 Vulkan SDK 和驱动时可追加 `--vulkan`。设置 `FFGPU=target/compiler/release/ffgpu` 可以只使用纯编译器。
- [多阶段测试](../tests/compiled.mm) 为矩阵乘法和 softmax 填入字面量，在同一个命令缓冲中连接两幅图片，并核对结果。Windows 使用 `scripts\check-d3d12.cmd`，WebGPU 使用 `node tests/modules.mjs`。完整验证范围见 [测试说明](validation.zh.md)。
