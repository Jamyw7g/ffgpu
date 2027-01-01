# FFGPU 0.3.2 后端兼容性

[English](compatibility.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md)

**五个目标都可以编译算子、图片和 3D 场景。** 直接运行还取决于本机设备和驱动。Apple Silicon 上优先用 Metal，已有 Vulkan 工程可以使用 MoltenVK。Windows 的 D3D12 路径和非 Mac 设备需要在目标机上补做验证。

这份表区分了三件事。`compile -t` 选择导出格式。`run --device` 选择原生运行时设备。浏览器由 JavaScript 创建 `GPUDevice`。同一份 `.ff` 在构建机上可以编译给其他平台。

## 实际运行范围

下表记录本项目在 Apple M4 Pro 上的结果。**实测**表示直接调用和独立加载导出程序均执行过，并与参考结果比较。**离线**表示只验证过编译、链接或文件内容。单个测试通过不保证所有驱动都能运行。

| 后端 | 算子 | 2D 图片 | 3D 与深度 | 本轮验证环境 |
|---|---|---|---|---|
| Metal | 实测 | 实测 | 实测 | macOS，原生运行时及独立 Objective-C++ 宿主 |
| Vulkan | 实测 | 实测 | 实测 | macOS，Vulkan Loader 与 MoltenVK。未覆盖原生 Linux 或 Windows 驱动 |
| OpenGL | 4.3 离线 | 4.1 实测 | 4.1 实测 | macOS CGL。明确选择此设备运行算子会返回错误 |
| D3D12 | 离线 | 离线 | 离线 | DXC、DXIL、Windows x64 交叉链接已检查。硬件与 WARP 待测 |
| WebGPU | 实测 | 实测 | 实测 | Node.js 与 Dawn、macOS 无头 Chrome 159，覆盖直接运行和独立模块 |

**如何理解这些结果**

- 29 份 [`.ff` 示例](../examples/) 覆盖 11 个算子、8 个图片程序和 10 个场景。全部导出了五种目标。116 个 C++ 头文件通过编译，29 个 `program.mjs` 通过语法检查。另有 11 组算子、20 组图片、14 组场景用于独立宿主的数值或像素对照，覆盖范围如上表。
- [同源对照测试](../tests/native.rs)先执行一个 `Program`，再把它导出给独立进程。对照算子形状与数值、图片通道、场景颜色和浮点深度。[WebGPU 对照测试](../tests/browser.mjs)用同样的办法验证 JavaScript 接口。
- 生成头文件的宿主额外实测了 Metal 和 Vulkan 算子、Metal 和 OpenGL 图片及场景。Vulkan 图形执行使用清单加载器。D3D12 的 HLSL 转成 SPIR-V 后在 Vulkan 上执行过部分图形用例，未计入 D3D12 实测。

## 编译产物和宿主要求

| 目标 | 直接调用 | 离线输出 | 已有工程怎样接入 |
|---|---|---|---|
| `metal` | `--device metal` | [MSL 2.2](https://developer.apple.com/documentation/metal/mtllanguageversion/version2_2)，`.metal` | [Objective-C++](../examples/compiled/metal.mm) 包含 `NAME.metal.hpp`，创建管线并编码进当前命令缓冲 |
| `vulkan` | `--device vulkan` | [SPIR-V](https://docs.vulkan.org/guide/latest/what_is_spirv.html) 1.0，`.spv` | [Vulkan 示例](../examples/compiled/vulkan.cpp) 使用 Vulkan 1.1 和 Vulkan-Hpp。生成的 `NAME.vulkan.hpp` 只依赖 Vulkan C 头文件 |
| `opengl` | `--device opengl` | 桌面 GLSL 4.10 图形 `.vert`、`.frag` 和 4.30 计算 `.comp` | 在 `NAME.opengl.hpp` 前包含 GL 函数加载器。宿主创建上下文并绑定帧缓冲。[图片](../examples/compiled/opengl.cpp) · [场景](../examples/compiled/scene_gl.mm) |
| `d3d` | `--device d3d` | HLSL 2018，目标 [Shader Model 6.0](https://learn.microsoft.com/en-us/windows/win32/direct3dhlsl/hlsl-shader-model-6-0-features-for-direct3d-12)，可选 `.dxil` | [D3D12 示例](../examples/compiled/d3d12.cpp) 使用带 DXIL 的 `NAME.d3d.hpp`。导出时传 `--dxc dxc` |
| `webgpu` | JavaScript `Runtime.create()` | WGSL，`.wgsl` 和 `program.mjs` | [`load(device)`](../tests/modules.mjs) 使用现有设备。浏览器需支持 WebGPU，使用 [安全上下文](https://developer.mozilla.org/en-US/docs/Web/API/WebGPU_API) |

[着色器生成器](../src/backend.rs)决定输出版本。[原生运行时](../src/runtime.rs)通常由 wgpu 驱动，在 macOS 上显式选择 OpenGL 时使用 CGL。驱动对运行时、编译器和示例宿主的要求可能不同。`SPIR-V 1.0` 是文件版本，`Vulkan 1.1` 是本仓库示例创建设备时使用的 API 版本。

### 各平台的注意事项

- **Apple Silicon** 的[系统 OpenGL 最高为 4.1](https://developer.apple.com/videos/play/wwdc2020/10631/?time=1555)。FFGPU 的计算路径使用 [`glDispatchCompute`](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glDispatchCompute.xml) 和 GLSL 4.30，Mac 上可导出这些文件，运行算子时选 Metal 或 Vulkan。桌面 GLSL 输出未面向 WebGL、OpenGL ES 或旧版兼容模式。
- **Windows** 目标为 Direct3D 12。原生导出可选择 [DXC](https://github.com/microsoft/DirectXShaderCompiler) 编译 DXIL。纯内存导出和 WebAssembly 编译器生成 HLSL。Windows 宿主需支持相应着色器和资源格式。
- **WebGPU** 在浏览器内编译源码需要 WebAssembly SDK，加载预编译的 `program.mjs` 时只需部署模块、清单、WGSL 和资源。JavaScript 编译器默认只生成 `webgpu`，使用 `{target:"all"}` 可导出五个目标。原生 CLI 没有 `--device webgpu`。
- **其他系统** 可依据可用的 wgpu 后端编译和试跑。未对 Linux、移动端、独立显卡、虚拟机或每个浏览器作出实测承诺。请在交付设备上跑下方检查。

## 哪些代码可以共用

| 程序 | 五个目标共用 | 需要宿主处理 |
|---|---|---|
| [算子](language.zh.md) | 固定形状 `f32`、广播、矩阵乘法、归约、Softmax、分阶段与内存复用 | 按槽位字节数准备缓冲区，传入张量与字面量，处理提交前后的同步 |
| [图片](rendering.zh.md) | 全屏三角形、逐像素公式、最多两张输入图、直通透明度的 RGBA8 结果 | 上传输入纹理，按编译尺寸分配颜色附件，维持左上原点约定 |
| [场景](scene.zh.md) | 静态网格、材质、灯光、自定义顶点与片元、透明混合、深度与抗锯齿 | 上传网格和常量，按序绘制，设置深度和混合。超采样时还需第二遍合成 |

直接调用会处理表中宿主的工作。离线导出使用 `--cpp NAME` 可以生成 C++17 绑定和命令编码函数，设备、队列、资源生命周期仍由应用管理。单独导出给 WebGPU 时省略 `--cpp`。需要处理原生坐标系差异时，参考[各后端示例](backends.zh.md)中对应的视口和读回方式，避免多翻转一次 Y 轴。

### 限制与性能

- 张量最多 6 维，单个张量最多 33,554,432 个 `f32` 元素，即 128 MiB。没有动态形状、混合精度或任意线程间同步。矩阵乘法只接受二维输入。
- 单边上限为 `min(16384, device_limit)`。2D 在片元内采样。3D 使用超采样，内部宽高均乘 `sqrt(samples_per_pixel)`。当设备单边允许 16,384 时，1、4、16 个样本的最大输出单边分别是 16,384、8,192、4,096。显存、读回缓冲区和同时存在的附件可能进一步限制分辨率。
- 程序默认输出 1280×720。图片可以跟随首个输入的尺寸。图片默认 1 个样本，场景在单边不超过 4,096 且总像素数不超过 8,388,608 时默认 4 个样本，其余默认 1 个。浏览器传入已有设备时应检查 [`device.limits`](https://www.w3.org/TR/webgpu/#limits)。
- 离线编译使用静态选择。`bench --out` 导出算子在当前设备和输入形状上实测选中的方案。`--variants` 为算子或场景保留额外候选，生成的 C++ 头文件用主方案。切换硬件、后端或驱动后请重新测量。见[调优策略](performance.zh.md)。
- 数学函数、累加顺序、三角形边缘和透明混合都可能产生跨设备差异。请按[数值与像素容差](validation.zh.md)判断，不要求不同后端生成字节完全相同的文件。

## 在自己的机器上复查

从项目根目录运行。源码版先执行 `cargo build --release --locked`。第一组命令可在没有 GPU 的构建机上生成五套目标代码。第二组以 Metal 为例，同时要求 GPU 和 CPU 参考校验。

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

成功时张量结果为 `[0, 0, 1, 5, 11]`，图片和场景输出为 640×360。深度文件应有 921,600 字节。测试明确指定的设备时，请看设备名和验证结果。`auto` 在设备初始化失败时可以回退 CPU，`gpu` 必须打开 GPU。

| 需要验证的目标 | 操作 |
|---|---|
| macOS OpenGL | 将图形命令中的 `metal` 换成 `opengl`，跳过算子 |
| macOS Vulkan | 二进制包用 `scripts/ffgpu-vulkan info` 和 `scripts/ffgpu-vulkan run examples/affine.ff --data @examples/affine.json --verify`。源码版需要 `--features moltenvk` 及可用的 Loader 和驱动 |
| Windows D3D12 | 在 Windows x64 包根目录运行 `scripts\check-d3d12.cmd`，软件路径用 `scripts\check-d3d12.cmd --warp`。分别记录结果 |
| WebGPU | [浏览器运行和离线编译](integration.zh.md#webgpu)。Node.js 与 Dawn 可运行 `node tests/browser.mjs` 和 `node tests/modules.mjs` |

## 示例集实测与复现

原始记录按[原生直接调用](compatibility-m4-pro.json)、[独立宿主加载导出文件](compatibility-exported.json)和[浏览器双入口](compatibility-chrome.json)分别保存。表中按 `examples/` 根目录的源文件计数，每份只计一次。除纯编译行外，只有直接调用与加载导出结果都通过 CPU 对照才计为通过。算子使用固定种子的 `--demo` 数据，图形测试尺寸为 321×197，3D 每像素 4 个样本。

| 路径 | 算子 | 图片 | 3D | 判据 |
|---|---:|---:|---:|---|
| 纯编译器 | 11/11 | 8/8 | 10/10 | 五目标文件、清单和原生头文件 |
| Metal | 11/11 | 8/8 | 10/10 | `--verify` 和独立宿主的 CPU 对照 |
| Vulkan / MoltenVK | 11/11 | 8/8 | 10/10 | `--verify` 和独立宿主的 CPU 对照 |
| OpenGL 4.1 | 跳过 11 项 | 8/8 | 10/10 | `--verify` 和独立宿主，系统只支持图形路径 |
| Chrome 159 / WebGPU | 11/11 | 8/8 | 10/10 | WebAssembly 直接编译与独立 `program.mjs` 各对照 CPU |
| D3D12 | 待测 | 待测 | 待测 | 未在 Windows 设备执行 |

[原生测试脚本](../tests/compatibility.py)需要 Python 3 和本机的 `ffgpu`，默认只验证导出。第二条命令适用于 macOS 的 Metal 和系统 OpenGL。Windows 可改为 `--device d3d`，有 Vulkan 驱动的机器可用 `--device vulkan`。脚本打印 JSON，任何失败都返回非零退出码。

```sh
python3 tests/compatibility.py --cli target/compiler/release/ffgpu
python3 tests/compatibility.py --device metal --device opengl
```

[浏览器测试](../tests/browser-smoke.mjs)需要浏览器包中的 `out/browser/` 和 `out/direct/`。在解压目录执行 `python3 -m http.server 8000 --bind 127.0.0.1`，用支持 WebGPU 的浏览器打开 `http://127.0.0.1:8000/`，在控制台运行以下代码。

```js
const {checkWebGPU, checkExamples} = await import("./tests/browser-smoke.mjs");
console.log(await checkWebGPU());
console.log(await checkExamples());
```

第一项对照 `affine`、`gradient` 和 `ball` 的两条路径。实测返回 `[0,0,1,5,11]`、921,600 个图像字节和约 0.987536 的球体中心深度。第二项用浏览器编译器逐一加载 29 个示例并在设备上执行，检查张量与图形结果的基本约束。这两个检查无需生成 CPU 参考文件。

### 两条路径逐例对照 CPU

在源码包、浏览器包或原生完整包根目录运行[参考数据生成测试](../tests/example_exports.rs)。它在 `target/example-exports/` 写出五个目标、输入与 CPU 结果，使用单独的构建目录。首次构建需 Rust 和 Cargo。只生成参考文件时不需要 GPU。

```sh
cargo test --locked --release --no-default-features --target-dir target/compiler --test example_exports -- --ignored --nocapture
```

用上方本地服务器和浏览器包中的 SDK，在控制台执行以下代码。它会在同一台设备上运行浏览器编译器生成的程序和刚刚离线生成的模块，各自对照同一份 CPU 输出。源码版先按[接入指南](integration.zh.md#webgpu)构建浏览器 SDK。

```js
console.log(await (await import("./tests/browser-smoke.mjs")).checkExamples({compare:true}));
```

在 macOS 运行下方命令可额外验证独立原生宿主。需要 `target/ffgpu-native`。从源码构建宿主用 `scripts/build-native --vulkan`，若只验证 Metal 和 OpenGL，用 `scripts/build-native` 并从列表中删去 `vulkan`。Vulkan 环境配置见[平台说明](backends.zh.md#vulkan)。输出汇总在 `target/example-exports/index.json`。

```sh
FFGPU_EXAMPLE_HOSTS=metal,vulkan,opengl cargo test --locked --release --no-default-features --target-dir target/compiler --test example_exports -- --ignored --nocapture
```

在这组确定性输入上，独立原生宿主和 Chrome 的张量最大绝对误差均约为 `3.43323e-5`，图片最大通道差为 1/255。每个 3D 场景的 63,237 个像素中，单帧颜色超差最多 4 个，深度超差最多 2 个，均通过[误差判定](validation.zh.md#误差判定)。该结果只覆盖列出的分辨率、数据和设备。

[语言手册](language.zh.md) · [直接调用](integration.zh.md) · [原生调用代码](native-code.zh.md) · [完整测试方法](validation.zh.md)
