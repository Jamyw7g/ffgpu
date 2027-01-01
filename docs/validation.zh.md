# 测试与复现

[English](validation.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

在仓库根目录执行。依赖由 `Cargo.lock` 固定。运行普通测试不需要 GPU，硬件和外部编译器测试通过 `--ignored` 显式启动。

[示例集实测](compatibility.zh.md#示例集实测与复现)覆盖 29 个不同源文件。下文的测试用例另行计数。

## 0.3.2 双入口验证

在 Apple M4 Pro 上，先把同一份源码交给 `Runtime`，再用离线编译器生成独立包交给原生程序。两次运行分别对照 CPU 参考实现。下方的 0.3.1 表格保留旧版单采样结果。

| 内容 | 本轮检查 |
|---|---|
| 公共前端 | 默认和全部特性各通过 36 项常规测试，关闭默认特性通过 14 项。文件和内存编译产物逐字节比对，覆盖算子、图片、模型、贴图、材质、自定义着色器和五种目标 |
| 直接调用 | C、C++、Rust 验证输入更新、运行、滤镜和错误处理。Metal 与 Vulkan 可运行三类程序。macOS OpenGL 4.1 可运行图片和 3D，查询报告单边上限 16,384 |
| 独立编译 | 关闭 `native` 的 CLI 和动态库可以在不创建设备的情况下编译五个目标。编译器动态库导出 10 个 C 函数。WASM 前端无外部导入，内存资源通过五目标检查 |
| 生成的原生调用 | Metal 与 Vulkan 头文件独立运行 `affine.ff` 得到 `0 0 1 5 11`。OpenGL 生成 640×360 渐变。Metal 验证了两阶段矩阵与 softmax、纹理直连、场景颜色及深度。D3D12 的 C++ 宿主通过交叉链接 |
| 原生宿主 | 11 组算子、20 组图片、14 组场景使用导出文件对照 CPU。Metal、Vulkan 和 Dawn WebGPU 覆盖三类。OpenGL 4.1 覆盖图形，OpenGL 4.3 计算着色器经过离线校验 |
| JavaScript | Node.js 和 Dawn 验证直接执行 `.ff`、内存包、独立 `program.mjs` 和 `examples/direct.mjs`。M4 Pro 上的 Chrome 159 验证了 29 个示例，直接调用与导出结果均已独立对照 CPU。其他浏览器和适配器尚未验证 |
| Windows x64 | MSVC 目标通过类型检查。交叉链接 CLI、DLL、导入库、C++ 示例、测试和独立 D3D12 宿主。检查了完整运行库的 45 个 C 导出符号、12 个示例与 34 个图形测试包的 DXIL 索引。D3D12 和 WARP 的实际执行尚待 Windows 验证 |

### 同源编译与调用

```sh
cargo test --locked --test packages --test workflows
cargo test --locked --no-default-features
cargo build --locked --release
clang++ -std=c++17 -O2 -Iinclude tests/direct.cpp -Ltarget/release -lffgpu -Wl,-rpath,"$PWD/target/release" -o target/tests-direct
target/tests-direct cpu
target/tests-direct metal
target/tests-direct opengl
FFGPU_TEST_BACKEND=metal cargo test --locked --release --test workflows -- --ignored
```

浏览器 SDK 的构建和加载见[接入文档](integration.zh.md#webgpu)。纯编译检查只需 Node.js 和生成的 SDK。后两项需要安装 `webgpu` 包，或把 `FFGPU_DAWN` 设为它的入口文件。最后一项使用随二进制包提供的导出目录。

```sh
node tests/browser.mjs --offline
node tests/browser.mjs
node tests/modules.mjs
```

### 原生调用代码

```sh
cargo build --locked --release --no-default-features --lib --bin ffgpu --target-dir target/compiler
FFGPU=target/compiler/release/ffgpu scripts/check-compiled
FFGPU=target/compiler/release/ffgpu scripts/check-compiled --vulkan
```

前两行可在有 Metal 和 OpenGL 4.1 的 Mac 上复现。第三行额外需要 `VULKAN_SDK` 与可用 Vulkan 驱动。若 `target/ffgpu-native` 存在，脚本还会在 Metal 与 OpenGL 上分别逐字节比较颜色 PNG 和浮点深度。Windows 测试见 [D3D12](native-code.zh.md#d3d12)。

- [同源测试](../tests/native.rs) 的 `one_program_two_paths` 将同一 `Program` 分别交给直接调用接口和独立宿主，对照算子、图片及场景。Metal 与 Vulkan 覆盖全部三种，macOS OpenGL 覆盖图形。WebGPU 对应测试在 [browser.mjs](../tests/browser.mjs)。
- [编译器测试](../tests/packages.rs) 比对 CLI、内存 API、指定算子调度的产物，并检查错误模块名不会写出文件。`bench --cpp affine` 在 Metal 实测后生成的头文件和 WebGPU 模块也已分别运行。
- 1280×768 版 `studio.ff` 和 321×197 非对齐分辨率均已实测。只给生成的 Metal 应用提供 28 个网格、贴图和常量文件，输出颜色和深度与读取完整清单的独立 Metal 宿主逐字节相同。另外用 `ball.ff` 和 `studio.ff` 在 199×131 下验证了 OpenGL 的 1、4、16 倍采样，六组颜色和深度均逐字节匹配各自的 OpenGL 参考程序。下表列出相对于 CPU 光栅化的差异。

### 4 倍采样的静物场景

`examples/studio.ff` 的输出为 1280×768，内部渲染为 2560×1536。独立宿主读包运行后对比 983,040 个像素。颜色列统计任一通道偏差超过 3/255 的像素数，深度列统计绝对误差超过 0.00002 的像素数。

| 宿主 | 颜色 | 深度 | 平均通道偏差，满分 255 |
|---|---:|---:|---:|
| Metal | 32 | 0 | 0.000814 |
| OpenGL 4.1 | 71 | 0 | 0.001213 |
| Vulkan / MoltenVK | 32 | 0 | 0.000814 |
| Vulkan 加载 DXC 生成的 SPIR-V | 32 | 0 | 0.000814 |
| WebGPU / Dawn | 32 | 0 | 0.00081 |

同一设备另通过了 16,384×16,384 的 Metal 图片生成与回读，以及 16,384×9,830 的单采样静物绘制。3D 超采样还受内部颜色和深度目标尺寸限制。见[尺寸与抗锯齿](scene.zh.md#尺寸与抗锯齿)。

## 1. 离线与命令行

```sh
cargo build --release --locked
cargo fmt --all -- --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --locked
```

[compiler.rs](../tests/compiler.rs) 检查数组语义、诊断、广播、矩阵尾块、数值参考、融合、槽位复用、超大网格、绑定上限、深度限制和多目标生成。[cli.rs](../tests/cli.rs) 通过真实命令行验证输入推导、错误行列和打包结果。

## 2. 原生设备

```sh
target/release/ffgpu info
cargo test --release --locked --test gpu -- --ignored --test-threads=1
```

可用 `FFGPU_TEST_BACKEND` 指定 `metal`、`vulkan`、`opengl` 或 `d3d`。例如在已配置 MoltenVK 与 Vulkan Loader 的 Mac 上运行下列命令。

```sh
FFGPU_TEST_BACKEND=vulkan cargo test --release --locked --features moltenvk --test gpu -- --ignored --test-threads=1
```

[gpu.rs](../tests/gpu.rs) 在 23 个程序上遍历各自适用的候选，与 CPU 数值对照，再重复执行整图。缓存测试覆盖首次实测、重复命中、损坏后恢复、输入形状更换和数据更新。设备不可用时该测试会失败，避免通过 CPU 回退掩盖问题。

## 3. 独立着色器编译器

需要 PATH 上的 [glslang](https://github.com/KhronosGroup/glslang) 和 [SPIRV-Tools](https://github.com/KhronosGroup/SPIRV-Tools)。若有 [DXC](https://github.com/microsoft/DirectXShaderCompiler)，将 `FFGPU_DXC` 设为 `dxc` 或其绝对路径。下面的命令同时检查六项。

```sh
FFGPU_DXC=dxc cargo test --locked --test export external_validators -- --ignored --nocapture
```

[export.rs](../tests/export.rs) 逐个检查 GLSL，用 `spirv-val --target-env vulkan1.0` 验证 SPIR-V，再走 glslang HLSL 前端和 DXC 的 `cs_6_0` 编译。HLSL 需要指定 `-HV 2018`，因为向量条件表达式在 HLSL 2021 中有不同限制。对于 OpenGL，还会用 glslang 的 `-G` 生成 OpenGL 语义的 SPIR-V 并通过 `spirv-val --target-env opengl4.5` 复查。没有 DXC 时去掉环境变量，可运行其余五项。

## 4. 脱离 wgpu 加载导出文件

先生成小型测试包及 CPU 期望值。外部输入统一填 1，字面量使用源码中的值。覆盖恒等程序、标量、图像处理、普通和分块矩阵乘法、向量、分层归约、归一化、Softmax 与多阶段预测。

```sh
cargo build --release --locked
python3 tests/fixtures.py
```

### Metal 与 Vulkan

[hosts.mm](../tests/hosts.mm) 是 macOS 上的独立测试宿主。Metal 直接使用系统运行时编译 MSL。下面第二条构建命令额外启用 Vulkan，需要 Vulkan C++ 头文件、Loader 和 MoltenVK。若它们不在系统搜索路径，请为编译器添加相应的 `-I`、`-L` 参数，并配置驱动的 ICD 路径。

```sh
clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation tests/hosts.mm -o target/test-metal
target/test-metal out/fixtures/*

clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation -DFFGPU_VULKAN tests/hosts.mm -lvulkan -o target/test-hosts
target/test-hosts out/fixtures/*
```

### WebGPU

[webgpu.mjs](../tests/webgpu.mjs) 使用 [Dawn 的 Node WebGPU 包](https://github.com/dawn-gpu/node-webgpu) 加载浏览器版本的运行时。测试依赖可安装在 `target` 内，实际网页不需要 npm 包。

```sh
npm install --prefix target/web-test --ignore-scripts webgpu@0.6.2
FFGPU_DAWN="$PWD/target/web-test/node_modules/webgpu/index.js" node tests/webgpu.mjs out/fixtures/*
```

每个用例执行两次。带备选方案的测试包还检查报告里是否包含所有预期候选、是否出现候选错误。

## 5. 图片渲染

[图片测试](../tests/render.rs) 覆盖像素中心、通道顺序、透明度、边界、嵌套滤镜、三种输入文件格式、PNG 往返、尺寸上限、输入校验和五目标导出。硬件用例在 131×73 的非对齐画布上绘制 20 个程序，每个程序运行两帧，并更新使用中的输入图。另有缓存、损坏恢复、尺寸变化和选优结果检查。

```sh
FFGPU_TEST_BACKEND=metal cargo test --release --locked --test render -- --ignored --skip write_render_fixtures --test-threads=1
FFGPU_TEST_BACKEND=vulkan cargo test --release --locked --features moltenvk --test render -- --ignored --skip write_render_fixtures --test-threads=1
```

生成独立图片程序包、原始纹理和 CPU 对照帧。无 DXC 时可去掉两处 `FFGPU_DXC=dxc`。先做编译和链接检查，再直接加载导出的着色器。macOS 的原生测试需要系统提供 CGL 和 Metal。带 Vulkan 的构建还需要 Vulkan 头文件、Loader 和 MoltenVK。

```sh
FFGPU_DXC=dxc cargo test --release --locked --test render write_render_fixtures -- --ignored
FFGPU_DXC=dxc cargo test --locked --test export external_render_validators -- --ignored --nocapture

clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation -framework OpenGL tests/render_hosts.mm -o target/render-hosts
target/render-hosts out/render-fixtures/*

clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation -framework OpenGL -DFFGPU_VULKAN tests/render_hosts.mm -lvulkan -o target/render-all
target/render-all out/render-fixtures/*

export FFGPU_DAWN="$PWD/target/web-test/node_modules/webgpu/index.js"
node tests/render_web.mjs out/render-fixtures/*
node scripts/preview.mjs
node tests/preview.mjs --assets
cargo test --release --locked --test preview -- --ignored --nocapture
```

[OpenGL 与 Metal 宿主](../tests/render_hosts.mm)、[Vulkan 宿主](../examples/native/vulkan_picture.hpp) 和 [WebGPU 测试](../tests/render_web.mjs) 读取同一份纹理输入和输出参考。WebGPU 分别走字节数组和 GPU 纹理借用路径。`tests/preview.rs` 用 Dawn 执行预览包内的着色器，对照 CPU 生成的同尺寸 PNG。它不操作浏览器界面。

```sh
clang++ -std=c++17 -Iinclude tests/render_ffi.cpp -Ltarget/release -lffgpu -Wl,-rpath,@executable_path/release -o target/render-ffi-test
target/render-ffi-test cpu
target/render-ffi-test metal
target/render-ffi-test vulkan
```

[C 接口测试](../tests/render_ffi.cpp) 校验输入复制、无效指针和尺寸、同尺寸更新、失败后原内容保留，以及 RGBA 通道结果。显式选择 Vulkan 时须使用带 `moltenvk` 特性的 macOS 动态库。

## 6. 3D 网格与材质

macOS arm64 二进制包中，运行 `scripts/ffgpu-vulkan info` 可测试包内的 Vulkan Loader 1.4.370 与 MoltenVK 1.4.2。若要让下文的 Cargo 和 C 接口测试也使用它们，可以在当前终端设置以下两个路径。

```sh
export DYLD_LIBRARY_PATH="$PWD/target/vulkan/lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
export VK_DRIVER_FILES="$PWD/target/vulkan/etc/vulkan/icd.d/MoltenVK_icd.json"
```

[场景测试](../tests/scene.rs) 在 321×197 的非对齐画布上运行 14 组静态或动态场景。包括 OBJ、glTF、GLB、法线和金属度贴图、变换、模型复用、多盏灯、显式裁剪坐标、屏幕边界和近裁剪面、深度开关、透明排序、丢弃、自定义插值与数学函数。另有文档片段、错误诊断、缓存恢复、相机更新、动态时间和 CLI 文件导出检查。`view` 测试会解压单文件网页并检查着色器、常量、网格、纹理、PNG、源码转义和错误时的原文件保护。

```sh
cargo test --locked --test scene
FFGPU_TEST_BACKEND=metal cargo test --release --locked --test scene graphics_device -- --ignored --test-threads=1
FFGPU_TEST_BACKEND=opengl cargo test --release --locked --test scene graphics_device -- --ignored --test-threads=1
FFGPU_TEST_BACKEND=vulkan cargo test --release --locked --features moltenvk --test scene graphics_device -- --ignored --test-threads=1
FFGPU_TEST_BACKEND=metal cargo test --release --locked --test scene resident_postprocessing -- --ignored
FFGPU_TEST_BACKEND=vulkan cargo test --release --locked --features moltenvk --test scene resident_postprocessing -- --ignored
```

`graphics_device` 还会匹配缓存测试。`resident_postprocessing` 通过 wgpu 一次提交三维、描边和缩小混合三个阶段，检查两帧的结果、直连和读回重新上传的一致性，拒绝深度纹理和错误输入数。macOS 的 OpenGL 使用单独的 CGL 路径，不经过这个 wgpu 接口。

### 着色器和独立宿主

```sh
FFGPU_DXC=dxc cargo test --release --locked --test scene write_scene_fixtures -- --ignored
node tests/scene_validate.mjs out/scene-fixtures/*
node tests/scene_dx12.mjs out/scene-fixtures/*
```

没有 DXC 也可只运行第一行并去掉 `FFGPU_DXC=dxc`，仍能导出五种目标的源文件或中间表示和 CPU 期望帧。[外部验证脚本](../tests/scene_validate.mjs) 需要 glslang、spirv-val 和 DXC。它链接 GLSL 顶点与片元程序，校验 Vulkan 1.0 模块，并读取 DXIL 反汇编。额外将 HLSL 用 DXC 生成 `.hlsl.spv`，保留 DirectX 内存布局，对顶点位置应用 Vulkan 的 Y 适配，以便独立检验 HLSL 翻译结果。

```sh
clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation -framework OpenGL tests/scene_hosts.mm -o target/scene-hosts
target/scene-hosts out/scene-fixtures/*
target/scene-hosts --generic out/scene-fixtures/*

clang++ -std=c++20 -fobjc-arc -framework Metal -framework Foundation -framework OpenGL -DFFGPU_VULKAN tests/scene_hosts.mm -lvulkan -o target/scene-all
target/scene-all out/scene-fixtures/*
target/scene-all --generic out/scene-fixtures/*
target/scene-all --hlsl out/scene-fixtures/*
target/scene-all --hlsl --generic out/scene-fixtures/*
```

[Metal 和 OpenGL 宿主](../tests/scene_hosts.mm) 与 [Vulkan 宿主](../examples/native/vulkan_scene.hpp) 直接读取清单、顶点、索引、常量、贴图和导出程序。`--generic` 启用通用着色器，`--hlsl` 只执行由 DXC 生成的 SPIR-V。编译 Vulkan 版本需按实际的 Vulkan SDK 路径提供头文件、Loader 和 MoltenVK。与张量测试相同，先安装 Node WebGPU 包并设置 `FFGPU_DAWN`，再运行下列命令。

```sh
node tests/scene_web.mjs out/scene-fixtures/*
node scripts/scene_preview.mjs
node tests/scene_preview.mjs --assets
node tests/scene_preview.mjs
```

[WebGPU 测试](../tests/scene_web.mjs) 利用 Dawn 创建管线、校验候选、更新相机和时间，并检查外部目标、资源释放与重复读回。[预览包测试](../tests/scene_preview.mjs) 读取 HTML 内嵌数据，核对 6 个压缩包、线稿滤镜、源文件与 18 张 PNG。Dawn 另外执行内嵌程序，比较从三维颜色纹理直接描边和通过 CPU 中转的结果。`--assets` 仅校验资源和脚本语法。

### C 接口和 Windows

```sh
clang++ -std=c++17 -Iinclude tests/scene_ffi.cpp -Ltarget/release -lffgpu -Wl,-rpath,@loader_path/release -o target/test-scene
target/test-scene cpu
target/test-scene metal
target/test-scene opengl
target/test-scene vulkan
```

[Windows 独立宿主](../tests/scene_dx12.cpp) 直接加载 DXIL 和预先整理的资源列表，无需安装 Node 或 FFGPU 运行库。Windows x64 二进制包已包含该程序、测试数据和 CPU 期望帧。在解压根目录运行 `scripts\check-d3d12.cmd` 即可检查 CLI、DLL 和两套 DXIL，传入 `--warp` 时只用软件设备检查 DXIL。也可从 PowerShell 分步运行。

```powershell
.\target\release\ffgpu.exe run examples\studio.ff --device d3d --verify --bench 21 -o out\demo.png
.\target\release\test-scene.exe d3d
$cases = (Get-ChildItem .\out\scene-fixtures -Directory).FullName
.\target\release\scene-dx12.exe $cases
.\target\release\scene-dx12.exe --generic $cases
```

独立宿主需要支持 Shader Model 6.0 的 D3D12 设备。可以把 `--warp` 放在场景目录列表之前，单独测试系统 WARP 软件设备。若从源码重建，在 Visual Studio x64 开发者终端先执行 `scripts\build-native.cmd` 构建 PNG 示例，再执行 `cl /std:c++17 /EHsc /O2 tests\scene_dx12.cpp d3d12.lib dxgi.lib dxguid.lib /Fe:target\release\scene-dx12.exe`。使用 DXC 生成测试包时编译器会一并写出资源列表。用 `node tests/scene_dx12.mjs $cases` 可独立核对两套索引和 DXIL 文件。FFGPU 的 `--device d3d` 通过 wgpu 的 D3D12 路径执行，与独立 DXIL 宿主分开测试。

### 误差判定

CPU 独立完成裁剪、三角形覆盖、透视校正插值、深度、材质和混合。全图内每个像素的任一 RGBA 通道差大于 3/255 计一次颜色超差，深度差大于 0.00002 计一次深度超差。两者各自最多允许 0.5% 像素超差，并要求 RGBA 平均通道差不超过 1/255。GPU 之间的调优候选比较更加严格，要求每个像素都在阈值内。

实际光栅化在三角形边缘和不连续分支处有少量差异。函数压力场景有 182 / 63,237 个颜色超差像素，其中 181 个位于穿过像素中心的两根中轴上，那里恰好使用了 `sign(uv-.5)` 与 `uv >= .5`。早期[静物图](scene.zh.md) 在 Metal 上的 1,244,160 像素中有 8 个颜色超差、2 个深度超差。检查透明或轮廓敏感的应用时也应查看最大误差及出错位置。

## 0.3.1 原生示例验证

[编译与加载指南](backends.zh.md) 给出普通用户的运行命令。下面验证独立示例读取普通 `build` 目录的路径，不需要 CPU 参考文件作为输入。

```sh
cargo test --locked --test english
scripts/build-native
FFGPU_TEST_BACKEND=metal cargo test --release --locked --test native -- --ignored --nocapture
FFGPU_TEST_BACKEND=opengl cargo test --release --locked --test native -- --ignored --nocapture
```

若使用已配置 Vulkan Loader、ICD 和 `VULKAN_SDK` 的 Mac，可再做 Vulkan 测试。

```sh
scripts/build-native --vulkan
FFGPU_TEST_BACKEND=vulkan cargo test --release --locked --test native -- --ignored --nocapture
```

[集成测试](../tests/native.rs) 在新的临时目录逐个生成单后端导出，运行 `ffgpu-native` 并读取输出 PNG 和原始深度。涉及动态时间、通用和特化着色器、透明场景、无输入及单双输入滤镜、外部张量输入及错误形状。已在 Metal、OpenGL 和 Vulkan 运行。OpenGL 部分仅测图形。[英文检查](../tests/english.rs) 扫描项目源代码、示例、程序提示与 Markdown 代码。Unicode 名称和路径仍有独立测试。

### 普通场景包实测

将 `studio.ff` 以 1280×768 导出，分别由四个独立加载器绘制，解码 PNG 和 D32F 数据，与同尺寸 CPU 参考帧对比。`wave.ff` 使用 1001×601、`--generic --time 0.6` 检查变体、时间覆盖和非对齐行宽。

| 宿主 | 静物颜色超差像素 | 静物深度超差像素 | 静物平均通道差，单位为 1/255 | 波面颜色 / 深度超差像素 |
|---|---:|---:|---:|---:|
| Metal | 27 | 7 | 0.001861 | 6 / 2 |
| OpenGL 4.1 | 33 | 7 | 0.002158 | 6 / 2 |
| Vulkan / MoltenVK | 27 | 7 | 0.001862 | 6 / 2 |
| WebGPU / Dawn | 27 | 7 | 0.001861 | 6 / 2 |

上述四个后端均在同一台 M4 Pro 上执行。静物共 983,040 像素，波面共 601,601 像素。各项均符合前述判定。图片程序的日落与玻璃球在三个 macOS 独立后端的最大通道差均为 1/255。玻璃球参考结果使用各自日落 PNG 作为输入。不同后端的微小误差不代表逐字节相等。

[Metal 性能对照](backends.zh.md#metal-内核性能实测) 单独测量内核时间。Windows 的 `ffgpu-d3d12.exe` 和验证程序均已交叉链接，普通场景包和测试包的两套索引也都已与清单核对。D3D12 硬件与 WARP 的实际执行仍需 Windows。

## 0.3.1 测试环境与历史结果

- Apple M4 Pro、macOS 27.3.1、Rust/Cargo 1.101.0、wgpu 与 Naga 30.0.2。多种 API 使用同一台 Mac。
- 张量部分的 7 项编译器测试、2 项 CLI 测试通过。Metal 与 Vulkan 分别通过调优候选和缓存测试。149 个计算内核变体通过 894 项外部检查。11 组计算包经原生 Metal、MoltenVK 1.4.2 和 Dawn WebGPU 0.6.2 执行并对照 CPU。
- 20 组图片程序均生成了 5 个目标的顶点与片元文件。GLSL 经 glslang 16.7.0 链接，SPIR-V 经 SPIRV-Tools 2026.5 校验。HLSL 经 glslang 编译，DXC 1.10 产出 40 份 DXIL。
- 独立加载导出文件后，OpenGL 4.1、Vulkan、Metal、Dawn WebGPU 各执行 20 组图片程序，实测最大通道差均为 1/255，容差为 2/255。原生 wgpu 的 Metal 和 Vulkan 均通过双帧与调优缓存回归。预览包脚本语法、六张内嵌图片和六个 WebGPU 程序的像素对照通过。
- 3D 部分的 9 项常规测试通过。14 个场景包含通用及特化程序，共 38 对 GLSL 成功链接，76 个 Naga SPIR-V、76 个 DXC SPIR-V 通过验证，76 个 DXIL 经 DXC 编译并检查。OpenGL、Metal 和 Vulkan 分别执行两种方案，Dawn 执行 WebGPU 包并对照参考帧。HLSL 通过 DXC 和 Vulkan 的额外执行共 28 帧。CPU、Metal、OpenGL 和 Vulkan 都通过场景 C 接口测试。
- Windows x64 的 MSVC 目标通过 Cargo 类型检查。基于 gnullvm 交叉生成 CLI、DLL 和导入库，检查 22 个 C 导出符号和系统导入。C++ 示例、DLL 接口测试和独立 D3D12 程序均已交叉链接。未在 Windows 启动这些二进制，DXC 生成 SPIR-V 的对照仅用于检验 HLSL 语义。
- 该版本的 D3D12 驱动执行、OpenGL 计算内核在驱动上运行、浏览器预览控件的手工操作和其他硬件仍待验收。CPU 对照不能证明任意表达式处处满足相同容差。
