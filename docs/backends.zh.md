# 从一份 .ff 到五个后端

[English](backends.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

用 [Runtime](integration.zh.md) 直接调用时，FFGPU 管理 GPU 设备、内存、管线和调度。已有原生工程时，`ffgpu compile` 会从同一份 `.ff` 生成着色器、绑定清单和所需资源。下面的示例只读取导出目录，运行时无需链接 FFGPU。两种接入方式都覆盖张量、图片与 3D 场景。

- [直接生成原生调用代码](native-code.zh.md) · [在应用中直接调用](integration.zh.md)
- [第一次运行](#第一次运行) · [三种做法怎么选](#三种做法怎么选) · [Metal 内核性能实测](#metal-内核性能实测)
- [Metal](#metal) · [OpenGL](#opengl) · [Vulkan](#vulkan) · [Direct3D 12](#direct3d-12) · [WebGPU](#webgpu)
- [图片程序](#图片程序) · [张量计算](#张量计算) · [接入实时应用](#接入实时应用) · [排错](#排错)

## 第一次运行

命令均从项目或解压包根目录运行。下文的 `target/release/ffgpu` 是编译器，`target/ffgpu-native` 是独立的 macOS 示例程序。前者读 `.ff`，后者只读导出目录。独立程序不链接 FFGPU 或 wgpu。

**macOS arm64 二进制包**已经包含这两个程序，可以直接运行下面四行。源码包先执行 `cargo build --release --locked` 和 `scripts/build-native`。Windows 用户请看 [Direct3D 12](#direct3d-12)。

```sh
target/release/ffgpu run examples/studio.ff --device metal --size 1280x768 --verify -o out/direct.png
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t metal,opengl -o out/demo
target/ffgpu-native metal out/demo -o out/metal.png --depth-raw out/metal.f32
target/ffgpu-native opengl out/demo -o out/opengl.png --depth-raw out/opengl.f32
```

第一行直接生成图片，第二行只生成文件，后两行分别让两个 API 加载同一份模型、材质和着色器。`out/metal.f32` 的长度为 `1280 * 768 * 4 = 3932160` 字节。若想直接查看深度图，可以给第一行加上 `--depth-out out/depth.png`。

![完整静物场景，陶瓷瓶、金属和自定义着色器](studio.png)

只想加载一个模型时，在 `examples` 下新建 `first.ff`，写入下面一行。模型路径相对于源文件解析。

```ff
draw("models/vase.glb")
```

把命令中的 `examples/studio.ff` 换成 `examples/first.ff` 即可。仓库中的 [vase.ff](../examples/vase.ff) 可直接用。也可以直接传入 `examples/models/vase.glb`、`.gltf` 或 `.obj` 文件。

### 选择执行设备或导出目标

| 程序 | 直接执行 | 导出给自己的宿主 |
|---|---|---|
| 算子 | `ffgpu run examples/affine.ff --data @examples/affine.json` | `ffgpu compile examples/affine.ff -t metal -o out/op` |
| 图片 | `ffgpu run examples/gradient.ff -o out/gradient.png` | `ffgpu compile examples/gradient.ff -t opengl -o out/picture` |
| 3D | `ffgpu run examples/ball.ff -o out/ball.png` | `ffgpu compile examples/ball.ff -t all -o out/ball` |

`--device` 选择当前进程实际使用的设备。需要硬件验证时指定后端并加 `--verify`，`auto` 允许设备初始化失败时回退 CPU。`-t` 或 `--target` 决定生成哪些文件。可以在 Mac 上导出 D3D12，也可以在 Windows 上导出 Metal。运行导出程序时才需要相应平台的驱动。WebGPU 由 JavaScript 创建设备，CLI 没有 `--device webgpu`。

**修改导出的着色器后**，请运行对应的独立宿主。`ffgpu run examples/studio.ff` 会重新处理源程序，不读取你修改的 `out/demo`。再次执行 `compile` 会重写同名文件。建议不同构建使用独立目录，尤其要避免把新清单和旧 DXIL 索引混用。

## 三种做法怎么选

| 比较项 | 直接使用 FFGPU | FFGPU 编译，原生 API 加载 | 手写 Metal、GLSL、HLSL 或 WGSL |
|---|---|---|---|
| 谁管理设备与帧循环 | CLI 或 FFGPU 会话 | 你的应用 | 你的应用 |
| 日常修改 | 改 `.ff`，直接运行 | 改 `.ff`，重新导出，更新受影响的管线 | 改平台着色器和对应绑定 |
| 跨平台 | 同一套公式和场景，运行时选择设备 | 着色逻辑共享，各 API 仍需宿主 | 可用自己的跨编译工具，共用程度取决于工程 |
| 自动优化 | 可融合张量运算、复用槽位、实测候选和缓存 | 默认静态方案，可导出候选或张量实测方案 | 由应用、驱动和着色器工具链决定 |
| 数据传输 | CLI 会读回结果。Rust 图形接口可保留 GPU 纹理 | 可直接用现有纹理、缓冲区、帧图和命令队列 | 完全由应用安排 |
| 限制 | 受语言支持的类型、算子、材质和渲染状态约束 | 遵守清单的布局、绑定、坐标与同步约定 | 自行处理边界、数值、同步、资源寿命和兼容性 |
| 调试 | 可对照 CPU、查看调优报告 | 既能检查清单，又能捕获真实引擎帧 | 最容易对应到手写的底层代码 |
| 适合 | 学习、原型、批量出图、跨平台工具 | 已有游戏引擎、视频处理图或渲染器 | 已确认的热点、平台专有能力、特殊管线 |

**推荐起点**是用 FFGPU 完成第一版，保留 CPU 参考结果。有现成引擎时，把 `ffgpu compile` 放进资源构建步骤。只有分析器确认某个阶段确实受限，再单独替换该阶段的实现。一个 iOS 应用可以保留自己的 Metal 帧循环，只把滤镜或材质交由 FFGPU 生成。

手写原生程序更容易利用特定硬件功能，例如定制线程组协作、混合精度或独有渲染状态。当前 FFGPU 张量使用固定形状、连续行优先 `f32`，场景以静态网格为主。骨骼动画、自动阴影贴图和任意线程同步尚未内置。完整边界见[语言说明](language.zh.md)和[场景说明](scene.zh.md)。

### 同一场景怎样导出五个目标

```sh
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-all
```

省略 `-t` 默认生成五个目标。安装了 DXC 时，在上述命令中加上 `--dxc dxc` 可同时得到 DXIL。二进制包附带的 `out/studio-shaders` 已经包含五个目标、可用的通用变体和 DXIL，可以直接交给下面的宿主。

| 目标名 | [studio.ff](../examples/studio.ff) 中花瓶表面的一个程序 | 加载代码 |
|---|---|---|
| `metal` | `program3.vert.metal`、`program3.frag.metal` | [metal.hpp](../examples/native/metal.hpp) |
| `opengl` | `program3.vert`、`program3.frag` | [opengl.hpp](../examples/native/opengl.hpp) |
| `vulkan` | `program3.vert.spv`、`program3.frag.spv` | [vulkan_scene.hpp](../examples/native/vulkan_scene.hpp) |
| `d3d` | `program3.vert.hlsl`、`program3.frag.hlsl`，可附同名前缀的 `.dxil` | [d3d12.hpp](../examples/native/d3d12.hpp) |
| `webgpu` | `program3.vert.wgsl`、`program3.frag.wgsl` | [scene.mjs](../runtime/scene.mjs) |

上表中的编号仅适用于当前示例。实际程序根据 `draws[i].program` 找 `programs[index].stages`，每个阶段从 `shaders` 选目标，再取 `file` 和 `entry`。读取编译好的 DXIL 用 `binary`。不要把 `program3` 或 `main` 写死。不同目标的入口可能不同。

### 渲染附件与抗锯齿

场景包先检查 `resolve`。空值表示一次几何绘制阶段。非空时先按 `resolve.width` 和 `resolve.height` 分配可采样的临时颜色和深度附件，按清单完成所有网格绘制。再用 `resolve.stages` 的顶点和片元着色器，读取临时颜色与深度，在原始大小的目标上画一个全屏三角形。单采样管线的深度比较用 `always`，允许深度写入，关闭混合。下文的网格代码展示第一阶段，完整宿主均包含第二阶段。具体见[采样规则](scene.zh.md#尺寸与抗锯齿)。自行接入时也可用 `--aa 1` 生成只需第一阶段的包。

### 一个 draw 需要哪些数据

以静物场景的第 5 次绘制为例，数组下标从零开始。

| 清单字段 | 在本例中读到的值 | 宿主操作 |
|---|---|---|
| `draws[4].mesh` | `4` | 上传 `mesh4.vertices` 和 `mesh4.indices`，取 `meshes[4].index_count` 的值 45,696 |
| `draws[4].program` | `3` | 选择上表中的顶点和片元程序 |
| `draws[4].uniform` | `draw4.uniform` | 将 560 字节绑定到顶点、片元两个阶段的槽 0 |
| `draws[4].textures[0]` | `binding=1`、`texture=0` | 用 `textures[0]` 的宽高和文件创建基础色纹理 |
| `draws[4].depth_write`、`blend` | `true`、`false` | 写深度，关闭混合 |

顶点步长为 64 字节。位置、法线、UV、颜色和切线的偏移是 0、12、24、32、48，分别有 3、3、2、4、4 个 `f32` 分量。索引用 `uint32`。创建 RGBA8 UNORM 颜色目标和 D32F 深度目标，按清单清屏一次，按序绘制所有 `draws`。这里有 9 次绘制、93,682 个三角形，重复使用的程序只需创建一次。详见[所有绑定和透明混合规则](scene.zh.md#编译到五个后端)。

## Metal

**已有 Mac 或 iOS 工程**可以只带上导出目录和自己的加载代码。以下示例可执行文件使用 macOS 框架。移植到 iOS 时，取 [metal.hpp](../examples/native/metal.hpp) 的 Metal 部分接入现有设备和渲染目标，无需移植 macOS 的 CGL 和命令行入口。

```sh
target/release/ffgpu compile examples/wave.ff --size 1001x601 -t metal --variants -o out/wave-metal
target/ffgpu-native metal out/wave-metal --time 0.6 -o out/wave-metal.png
target/ffgpu-native metal out/wave-metal --time 1.2 --generic -o out/wave-generic.png
```

两次绘制复用磁盘上的同一份包。`--time` 仅修改内存中每个常量块的 `uniform.offsets.time` 字段，当前偏移 204 字节。`--generic` 优先加载通用代码，某一对着色器没有单独的通用版本时复用默认版本。

### 从 .metal 创建管线

在已有的 Objective-C++ 项目中，引入 [package.hpp](../examples/native/package.hpp) 和 [metal.hpp](../examples/native/metal.hpp)。下面展示如何从清单取出这一次绘制所用的两个函数。给定已创建的 `id<MTLDevice> device`，项目工作目录包含 `out/wave-metal`。

```objc
NSString *dir = @"out/wave-metal";
ScenePackage scene(dir, json(dir, @"manifest.json"));
Dict draw = scene.draws[0];
auto vs = metalFunction(device, dir, scene.code(draw, 0, @"metal"));
auto fs = metalFunction(device, dir, scene.code(draw, 1, @"metal"));
auto desc = [MTLRenderPipelineDescriptor new];
desc.vertexFunction = vs;
desc.fragmentFunction = fs;
desc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
desc.depthAttachmentPixelFormat = MTLPixelFormatDepth32Float;
```

`metalFunction` 读取源文件，调用 [Metal 源码编译接口](https://developer.apple.com/documentation/metal/mtldevice/makelibrary%28source%3Aoptions%3A%29) 创建库，然后按 `entry` 找函数。这条路径不需要先生成 `.metallib`。两个阶段分别建库，可避免同名入口冲突。随后按上面的布局设置 `desc.vertexDescriptor`，匹配渲染目标格式和混合模式，创建并缓存管线。

### 编码每次绘制

以下片段假设当前编码器已经设置对应管线、深度状态及目标。`uniforms`、`vertices`、`indices` 为已上传的 `MTLBuffer`。`textures` 按清单的纹理数组顺序排列。

```objc
[encoder setVertexBuffer:uniforms offset:0 atIndex:0];
[encoder setFragmentBuffer:uniforms offset:0 atIndex:0];
[encoder setVertexBuffer:vertices offset:0 atIndex:1];
for (Dict t in draw[@"textures"]) {
    [encoder setFragmentTexture:textures[number(t[@"texture"])] atIndex:number(t[@"binding"])];
}
Dict mesh = scene.meshes[number(draw[@"mesh"])];
[encoder drawIndexedPrimitives:MTLPrimitiveTypeTriangle
                   indexCount:number(mesh[@"index_count"])
                    indexType:MTLIndexTypeUInt32
                  indexBuffer:indices
            indexBufferOffset:0];
```

[Apple 的索引绘制接口](https://developer.apple.com/documentation/metal/mtlrendercommandencoder/drawindexedprimitives%28type%3Aindexcount%3Aindextype%3Aindexbuffer%3Aindexbufferoffset%3A%29)要求传索引元素数。不要把索引缓冲的字节数当成 `indexCount`。独立示例最后用 blit 读回私有目标并去掉每行填充。实时应用可在自己的渲染循环继续使用这些纹理，省去读回和 PNG 编码。

## OpenGL

```sh
target/release/ffgpu compile examples/paint.ff -t opengl --size 960x540 -o out/paint-gl
target/ffgpu-native opengl out/paint-gl --time 0.5 -o out/paint-gl.png
```

[paint.ff](../examples/paint.ff) 同时用到顶点位移、纹理采样、法线贴图和边缘光。`.vert` 与 `.frag` 都是 GLSL 4.10 文本。独立程序用 CGL 创建上下文和离屏 FBO。已有 OpenGL 应用可沿用自己的上下文。

1. 按阶段调用 `glShaderSource`、`glCompileShader`、`glAttachShader`，然后 [glLinkProgram](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glLinkProgram.xml)。检查编译和链接日志。
2. 用 `glVertexAttribPointer` 配置位置 0 到 4，绑定顶点与索引缓冲。把所有活动的 uniform block 都映射到绑定点 0。
3. 用片元清单的 `samplers` 将绑定号转换为 uniform 名称，调用 `glActiveTexture`、`glBindTexture` 和 `glUniform1i`。不要根据 GLSL 变量名猜测贴图顺序。
4. 按每个 draw 设置深度写入和混合状态。由 `glDrawElements` 提交索引三角形。

```cpp
glUseProgram(program);
GLint blocks = 0;
glGetProgramiv(program, GL_ACTIVE_UNIFORM_BLOCKS, &blocks);
for (int i = 0; i < blocks; ++i)
    glUniformBlockBinding(program, i, 0);
glBindBufferBase(GL_UNIFORM_BUFFER, 0, uniformBuffer);
glBindVertexArray(meshVAO);
glDepthMask(writeDepth ? GL_TRUE : GL_FALSE);
glDrawElements(GL_TRIANGLES, indexCount, GL_UNSIGNED_INT, nullptr);
```

完整代码见 [glProgram、glPicture 和 glScene](../examples/native/opengl.hpp)。导出的 GLSL 已做坐标适配，示例中 `glReadPixels` 的首行对应输出图顶部。若你直接绘制到窗口，按窗口呈现约定检查 Y 方向，避免再次翻转贴图和读回结果。

macOS 的 CGL 路径支持此处的 OpenGL 4.1 图形示例。计算着色器要求 [OpenGL 4.3 的计算派发](https://github.com/KhronosGroup/OpenGL-Refpages/blob/main/gl4/glDispatchCompute.xml)。macOS 新项目优先考虑 Metal，参见 [Apple 的 OpenGL 平台说明](https://developer.apple.com/library/archive/documentation/GraphicsImaging/Conceptual/OpenGL-MacProgGuide/opengl_intro/opengl_intro.html)。在 macOS 上，`ffgpu run examples/gradient.ff --device opengl -o out/gradient-gl.png` 和 `ffgpu run examples/ball.ff --device opengl -o out/ball-gl.png` 都直接调用 CGL。用 `ffgpu info --backend opengl` 可查看版本与渲染上限。

## Vulkan

**macOS arm64 二进制包**带本地 Vulkan Loader 和 MoltenVK。以下两条命令分别调用 FFGPU 和独立的 Vulkan 加载器。启动脚本只为子进程配置驱动路径。

```sh
scripts/ffgpu-vulkan run examples/studio.ff --size 1280x768 --verify -o out/vk-direct.png
scripts/ffgpu-vulkan native out/studio-shaders -o out/vk.png --depth-raw out/vk.f32
```

**从源码构建**时，在已设置 `VULKAN_SDK`、Loader 和可用 ICD 的 macOS 环境中运行下面的命令。`scripts/build-native --vulkan` 需要 SDK 的 `include/` 和 `lib/`。若只要导出 `.spv`，无需开启 `moltenvk` 特性或安装 Vulkan 驱动。

```sh
cargo build --release --locked --features moltenvk
scripts/build-native --vulkan
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t vulkan -o out/studio-vk
target/ffgpu-native vulkan out/studio-vk -o out/studio-vk.png
```

[SPIR-V](https://docs.vulkan.org/guide/latest/what_is_spirv.html) 已是二进制中间表示。示例用 Vulkan-Hpp 读取 32 位字并创建 `VkShaderModule`。模块的 `codeSize` 用字节计，着色阶段的 `pName` 使用清单的 `entry`。宿主示例选用 Vulkan 1.1 以上设备。

- [vulkan.hpp](../examples/native/vulkan.hpp) 创建实例、设备、队列、显存和图像，按可用性启用 portability 扩展。
- [vulkan_scene.hpp](../examples/native/vulkan_scene.hpp) 使用描述符集 0，绑定 0 为两个阶段共享的 `UNIFORM_BUFFER`。其余场景纹理用 `SAMPLED_IMAGE`，着色器按纹素读取，不需要独立 sampler。视口高度为正，深度范围为 0 到 1。
- [vulkan_picture.hpp](../examples/native/vulkan_picture.hpp) 处理没有顶点缓冲的全屏三角形。[compute.hpp](../examples/native/compute.hpp) 展示存储缓冲和跨阶段内存屏障。

在 Linux 或 Windows 工程复用 Vulkan 代码时，可以保留 Vulkan-Hpp 的资源和管线逻辑，改用项目自己的文件与 JSON 读取器。随附的加载器使用了 Foundation，编译脚本面向 macOS。

## Direct3D 12

**Windows x64 二进制包**带已编译的 DXIL 和两个互相独立的入口。以下为 PowerShell 命令。

```powershell
.\target\release\ffgpu.exe run examples\studio.ff --device d3d --size 1280x768 --verify -o out\direct.png
.\target\release\ffgpu-d3d12.exe out\affine --tensor 'x=-3,-1,0,2,5'
.\target\release\ffgpu-d3d12.exe out\sunset-shaders -o out\sky.png
.\target\release\ffgpu-d3d12.exe out\lens-shaders -i out\sky.png -o out\glass.png
.\target\release\ffgpu-d3d12.exe out\studio-shaders -o out\dx12.png --depth-raw out\dx12.f32
```

**编译自己的程序**时，需要可用的 [DXC](https://github.com/microsoft/DirectXShaderCompiler)。源码包先在 Visual Studio x64 开发者终端运行 `cargo build --release --locked` 和 `scripts\build-native.cmd`。只处理已有 DXIL 时无需再安装 DXC。

```powershell
.\target\release\ffgpu.exe compile examples\affine.ff -t d3d --dxc dxc -o out\affine-dx12
.\target\release\ffgpu-d3d12.exe out\affine-dx12 --tensor 'x=1,2,3,4,5'
.\target\release\ffgpu.exe compile examples\gradient.ff --size 640x360 -t d3d --dxc dxc -o out\gradient-dx12
.\target\release\ffgpu-d3d12.exe out\gradient-dx12 -o out\gradient-dx12.png
.\target\release\ffgpu.exe compile examples\wave.ff -t d3d --variants --dxc dxc -o out\wave-dx12
.\target\release\ffgpu-d3d12.exe out\wave-dx12 --time 0.6 -o out\wave.png
.\target\release\ffgpu-d3d12.exe out\wave-dx12 --generic --warp -o out\wave-warp.png
```

- CLI 目标名是 `d3d`。省略 `--dxc` 得到 HLSL 2018 源码。传入 `--dxc dxc` 后还会生成 `.dxil` 和资源索引 `program.dx12`。场景还会生成 `scene.dx12` 和 `generic.dx12`。没有另行编译通用变体的程序会在两个索引中使用同一套着色器。`--warp` 选择软件设备，不代表硬件帧率。
- 集成到现有引擎时，可直接读 `manifest.json` 中的 `binary`。若自行调用 DXC，按清单传入 `-HV 2018 -E ENTRY -T PROFILE -O3`，顶点、像素、计算阶段的 profile 分别为 `vs_6_0`、`ps_6_0`、`cs_6_0`。
- 3D 场景的 [D3D12 管线](https://learn.microsoft.com/en-us/windows/win32/direct3d12/managing-graphics-pipeline-state-in-direct3d-12) 使用 `LOC0` 到 `LOC4` 输入语义，常量 `b0`，纹理 `t1` 到 `t5`，均在 space 0。常量块有效数据为 560 字节，可按 256 字节对齐分配 768 字节。按绘制参数设置深度写入和混合，使用 `DrawIndexedInstanced`。
- [计算宿主](../examples/native/d3d12_compute.hpp) 按索引创建 SRV 和 UAV，对每个算子阶段执行 `Dispatch`。`--tensor x=-3,-1,0,2,5` 输出 `[0,0,1,5,11]`。每个输入可用一次 `--tensor`，也能以 `--tensor x=@input.f32` 读取连续的小端浮点数。
- [图形宿主](../examples/native/d3d12.hpp) 负责读取资源、创建根签名和绘制。[独立入口](../examples/native/d3d12.cpp) 用 Windows Imaging Component 读写 PNG。滤镜按输入顺序重复传 `-i`。带超采样的场景还要执行 `resolve`，通过 `--depth-raw` 可取得输出尺寸的浮点深度。

本次已验证 Windows x64 交叉编译、DXC 编译与 DXIL 反汇编。HLSL 也经 DXC 转换成 SPIR-V 并在 Vulkan 执行。尚未在 Windows 上执行 D3D12。包内提供 `.\scripts\check-d3d12.cmd` 和 `.\scripts\check-d3d12.cmd --warp` 以复现驱动测试。

## WebGPU

使用生成的 [program.mjs](integration.zh.md#webgpu) 可以直接传入应用的设备调用。只想看模型，用第一行生成单文件网页。需要从已有项目加载独立着色器，用下面的 `compile` 和[普通网页示例](../examples/native/webgpu.html)。

```sh
target/release/ffgpu view examples/studio.ff examples/wave.ff -o out/view.html
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t webgpu -o out/web-studio
python3 -m http.server 8000 --bind 127.0.0.1
```

在项目根目录启动本地服务器后，打开[独立加载页面](http://127.0.0.1:8000/examples/native/webgpu.html?scene=web-studio)。`scene` 指定 `out/` 下的目录名，页面按 HTTP 读取清单、WGSL 和资源。二进制包还预置了 `studio-shaders`、`wave-shaders`、`triangle`，可直接切换。源码包可用以下命令生成页面按钮对应的内容。

```sh
target/release/ffgpu compile examples/studio.ff --size 1280x768 -t webgpu -o out/studio-shaders
target/release/ffgpu compile examples/wave.ff --size 1001x601 -t webgpu --variants -o out/wave-shaders
target/release/ffgpu compile examples/shaders.ff --size 512x384 -t webgpu -o out/triangle
```

下面是核心调用。假设 HTML 位于项目根目录，包含 `<canvas></canvas>`，JS 以模块方式执行。

```js
import {loadScene} from "./runtime/scene.mjs";

const adapter = await navigator.gpu?.requestAdapter();
if (!adapter) throw Error("WebGPU is unavailable");
const device = await adapter.requestDevice();
const scene = await loadScene(device, "./out/web-studio/manifest.json");
const canvas = document.querySelector("canvas");
canvas.width = scene.width;
canvas.height = scene.height;
const context = canvas.getContext("webgpu");
context.configure({device, format:"rgba8unorm", alphaMode:"opaque"});
scene.setTime(0.6);
scene.draw(context.getCurrentTexture());
window.addEventListener("pagehide", e => {
  if (!e.persisted) scene.destroy();
});
```

示例根据清单中的 `animated` 判断是否显示播放按钮，从 `scene.initialTime` 开始计时。动画每帧重新取得 `getCurrentTexture()`，更新 `scene.setTime(seconds)` 后调用 `scene.draw(...)`。会话和管线可以复用。当前 [WebGPU 加载器](../runtime/scene.mjs) 要求目标格式和大小与清单相同。如果应用已有 BGRA8 交换链，先 `scene.draw()` 得到 RGBA8 纹理，再由应用的呈现通道采样这张图。参见 [WebGPU 画布约定](https://www.w3.org/TR/webgpu/#canvas-context)。

### 用 Node.js 无窗口渲染

[webgpu.mjs](../examples/native/webgpu.mjs) 使用 Node.js 22 或更新版本、Dawn 和同一份清单。浏览器页面不需要安装 npm 包。

```sh
npm install --prefix target/web-test --ignore-scripts webgpu@0.6.2
export FFGPU_DAWN="$PWD/target/web-test/node_modules/webgpu/index.js"
node examples/native/webgpu.mjs out/web-studio -o out/webgpu.png --depth-raw out/webgpu.f32
```

支持 `--time 0.6`、`--static` 和 `--generic`。默认允许加载器对带变体的场景做设备实测。单文件预览的静态参考图不能证明 WebGPU 已运行，可看页面是否提示 `Live WebGPU`。

## 图片程序

以先绘制日落、再添加玻璃球为例。第一步无需输入，第二步将日落 PNG 绑定为 `image`。

```sh
target/release/ffgpu run examples/sunset.ff --device metal --size 1280x720 -o out/sunset.png
target/release/ffgpu run examples/lens.ff --device metal -i out/sunset.png -o out/lens.png
```

同一效果也可以从导出文件生成。独立宿主通过 `manifest.json` 自动识别这是图片包。

```sh
target/release/ffgpu compile examples/sunset.ff --size 1280x720 -o out/sky
target/release/ffgpu compile examples/lens.ff --size 1280x720 -o out/glass
target/ffgpu-native metal out/sky -o out/sky.png
target/ffgpu-native opengl out/glass -i out/sky.png -o out/glass.png
```

第一张图由 Metal 绘制，第二张图由 OpenGL 处理。也可使用 `scripts/ffgpu-vulkan native out/glass -i out/sky.png -o out/glass-vk.png`。`layers.ff` 等双输入程序按顺序传入两次 `-i`。独立示例使用系统 ImageIO 解码，优先用 RGBA8 PNG 做逐像素验证。其他编码的色彩管理和透明通道舍入可能与命令行解码器不同。

图片模式无需网格、索引和场景常量。按 `inputs[].binding` 绑定纹理，提交三个顶点。Metal 调用 `drawPrimitives:vertexStart:vertexCount:`，OpenGL 调用 `glDrawArrays(GL_TRIANGLES,0,3)`，Vulkan 用 `vkCmdDraw`，D3D12 用 `DrawInstanced(3,1,0,0)`。直通 Alpha 和色彩约定见[图片导出接口](rendering.zh.md)。

在 WebGPU 里，下面的方式可以把两步连起来，中途无需 PNG 文件。`device` 已创建，模块路径从项目根目录计算。

```js
import {loadPicture} from "./runtime/render.mjs";

const sky = await loadPicture(device, "./out/sky/manifest.json");
const glass = await loadPicture(device, "./out/glass/manifest.json");
try {
  const texture = sky.draw();
  const rgba = await glass.run({image:texture});
  console.log(glass.width, glass.height, rgba.byteLength);
} finally {
  glass.destroy();
  sky.destroy();
}
```

`run` 会读回到 CPU。只想显示时用 `glass.draw({image:texture}, destination)`，令 `destination` 指向匹配的渲染目标。

## 张量计算

[affine.ff](../examples/affine.ff) 接收 5 个数，乘二、加一，再把负数置零。

```ff
x = input(5)
relu(x * 2 + 1)
```

```sh
target/release/ffgpu run examples/affine.ff --device metal --data @examples/affine.json --verify
target/release/ffgpu compile examples/affine.ff -o out/affine-demo
target/ffgpu-native metal out/affine-demo --data @examples/affine.json
target/ffgpu-native metal out/affine-demo --data '{"x":[1,2,3,4,5]}'
scripts/ffgpu-vulkan native out/affine-demo --data @examples/affine.json
```

[输入文件](../examples/affine.json) 中的 `[-3,-1,0,2,5]` 得到 `[0,0,1,5,11]`，内联的新输入得到 `[3,5,7,9,11]`。形状不变即可重复使用导出包。另一个示例 [predict.ff](../examples/predict.ff) 包含内置数据、矩阵乘法与 Softmax，无需 `--data`。

### 自己写执行器时

1. 按 `slot_bytes` 分配所有物理缓冲区。按 `inputs` 填入 `name` 对应的外部数据或 `values` 中的常量。槽容量可能大于本次输入的数据量。
2. 顺序处理 `stages`。每个阶段读取 `bindings` 的 `slot`、`binding`、`bytes` 和 `access`，使用本阶段选择的代码、`dispatch` 和 `workgroup`。`dispatch` 是工作组数量，`workgroup` 才是组内线程数。
3. 保证上一阶段的写入对后续阶段可见。完成后从 `output.slot` 读取 `output.bytes` 个字节，按 `output.shape` 解释。恒等程序可以没有任何计算阶段。

| 目标 | 对应操作 |
|---|---|
| Metal | [metalCompute](../examples/native/compute.hpp) 用 `setBuffer` 绑定槽，按 `metal_threadgroup_bytes` 分配线程组共享内存，用 `dispatchThreadgroups` 发起计算 |
| Vulkan | [vulkanCompute](../examples/native/compute.hpp) 将 set 0 的绑定设为 `STORAGE_BUFFER`，按清单 `vkCmdDispatch`，派发间加内存屏障 |
| OpenGL 4.3+ | 编译 `.comp`，使用 SSBO 和 `glBindBufferRange`，调用 `glDispatchCompute`。依赖派发间用 `GL_SHADER_STORAGE_BARRIER_BIT`，缓冲区读回前用 `GL_BUFFER_UPDATE_BARRIER_BIT` |
| D3D12 | `.hlsl` 或 DXIL，原始缓冲区的只读输入映射到 `tN`，写入映射到 `uN`，按资源状态设置转换和 UAV 屏障，调用 `Dispatch` |
| WebGPU | [loadFFGPU](../runtime/webgpu.mjs) 接受清单地址，`await model.run({x:new Float32Array([-3,-1,0,2,5])})` 返回扁平数组 |

已有 OpenGL 4.3 上下文和已链接计算程序时，`affine.ff` 的第一阶段可以这样调用。示例中的两个 SSBO 分别保存 5 个输入和 5 个输出，实际工程从清单中读取长度和绑定号。

```cpp
glUseProgram(program);
glBindBufferRange(GL_SHADER_STORAGE_BUFFER, 0, input, 0, 5*sizeof(float));
glBindBufferRange(GL_SHADER_STORAGE_BUFFER, 1, output, 0, 5*sizeof(float));
glDispatchCompute(1, 1, 1);
glMemoryBarrier(GL_BUFFER_UPDATE_BARRIER_BIT);
glBindBuffer(GL_SHADER_STORAGE_BUFFER, output);
float values[5];
glGetBufferSubData(GL_SHADER_STORAGE_BUFFER, 0, sizeof(values), values);
```

这个 OpenGL 计算片段需要支持 4.3 的驱动。macOS 独立宿主只为 Metal 和 Vulkan 实现了计算入口。更完整的 [Rust、C++ 和 JavaScript 张量示例](integration.zh.md) 展示了可复用会话。

## Metal 内核性能实测

问题是把同一条公式交给 FFGPU 生成，和手写 Metal 相比，内核本身要付出多少代价。这里使用 [map.ff](../examples/map.ff) 的 `relu(2*x+y)`。两个输入各有 4,194,304 个 `f32` 元素，输出也是同样长度。四个版本都在**同一个原生 Metal 程序**里运行。

| M4 Pro 上的实现 | 调度 | GPU 中位耗时 | 第 25 至 75 百分位 |
|---|---|---:|---:|
| FFGPU 离线默认 | 128 线程，每线程 4 个值 | 203.10 µs | 202.33–206.37 µs |
| FFGPU 本机选优 | 128 线程，每线程 1 个值 | 202.01 µs | 201.12–205.56 µs |
| 手写 Metal 标量 | 128 线程，每线程 1 个值 | 201.94 µs | 200.96–204.29 µs |
| 手写 Metal 向量 | 128 线程，每线程 4 个值 | 203.00 µs | 202.00–212.85 µs |

本次选优版和手写标量版相差约 0.07 µs，远小于单个实现的测量波动。对这条简单的逐元素公式，未观察到足以分出快慢的差距。这个结论只适用于本机、这组输入与这两种手写实现。矩阵乘法、复杂材质、3D 整帧和应用端到端延迟需要单独测量。

[原始样本与统计](native-metal-m4-pro.json) · [同一队列对照程序](../examples/native/compare_metal.mm) · [手写 Metal](../examples/native/map.metal)

### 怎样复测

```sh
target/release/ffgpu compile examples/map.ff -t metal -o out/map-static
target/release/ffgpu bench examples/map.ff --device metal --samples 21 --no-cache --out out/map-tuned
clang++ -std=c++20 -O2 -fobjc-arc -framework Foundation -framework Metal examples/native/compare_metal.mm -o target/compare-metal
target/compare-metal out/map-static out/map-tuned > out/map-comparison.json
```

程序先逐元素校验全部输出，再复用同一设备、队列、三块缓冲区和相同输入，轮换四个实现的先后顺序。每种实现先热身 8 轮，正式计时 32 轮，每轮在一个命令缓冲中派发 8 次。完成后用 [GPU 结束时间减开始时间](https://developer.apple.com/documentation/metal/mtlcommandbuffer/gpuendtime)，除以派发次数。上表合并运行 3 次得到的每种实现 96 个样本。

结果排除了设备初始化、编译、首次自动选优、输入上传、CPU 校验和读回。它比较代码生成质量。若要比较工具启动和真实应用开销，请分开记录 `prepare_ms`、`run_readback_ms` 和持续帧耗时。`ffgpu bench` 中的候选计时采用另一套计时流程，不能直接混入本表。详见[自动调优与性能记录](performance.zh.md)。

### 选优在哪里发生

| 使用方式 | 实际行为 |
|---|---|
| 默认 `compile` | 根据形状和程序静态选择，不查询部署机器的速度 |
| 张量 `bench --out DIR` | 本机实测并导出所选调度。换设备、驱动或形状后建议重新测量 |
| 张量或场景 `compile --variants` | 输出可用变体。独立 Metal、OpenGL、Vulkan、D3D12 示例不会自行跑调优器 |
| `ffgpu run examples/ball.ff --bench 21 --verify` | 在当前设备比较适用的通用和特化方案，对照 CPU，报告绘制耗时 |
| `ffgpu run examples/gradient.ff --bench 21 --verify` | 通过 wgpu 比较适用的 2D 采样实现。图片导出和 macOS CGL 的图片路径使用静态选择 |
| WebGPU 加载器 | 带候选的张量和场景包支持在目标设备测量。默认场景自动测量受像素数限制 |

自动选优的范围是编译器提供的合法候选。实测结果受设备负载、频率与输入分布影响，没有跨设备的全局最优保证。

## 接入实时应用

**用 FFGPU 运行库**时，C++ 可从 [scene.cpp](../examples/scene.cpp) 开始。下面的可执行文件需要链接 `libffgpu.dylib`，这一点与前面的独立宿主不同。

```sh
clang++ -std=c++17 -Iinclude examples/scene.cpp -Ltarget/release -lffgpu -Wl,-rpath,@loader_path/release -o target/scene-example
target/scene-example examples/studio.ff out/from-cpp.png metal
```

C 接口的 `ffgpu_scene_load` 创建一次会话，循环里可以反复 `ffgpu_scene_set_time`、`ffgpu_scene_set_camera`。`ffgpu_scene_render` 会读回像素，`ffgpu_scene_render_png` 还会编码文件。需要保留图形结果在 GPU 时，参考 [Rust 合成示例](../examples/scene_filter.rs)，它将 3D 画面直接送入 2D 描边程序。

**接入已有原生引擎**时，建议把离线、加载和每帧工作分开。

| 时机 | 做什么 |
|---|---|
| 构建素材 | `compile`，按平台打包清单、资源和需要的目标。仅加载可信的程序和模型 |
| 场景加载 | 解析清单，按唯一网格和贴图上传。按程序、目标格式、深度与混合状态缓存管线 |
| 每帧 | 更新本帧使用的常量，避免覆盖仍在使用的缓冲区。按绘制顺序绑定资源并提交 |
| 改变相机 | 更新视图投影矩阵、相机位置和方向，重新排序透明物体。WebGPU 可直接用 `scene.setCamera` |
| 输出 | 实时显示时继续使用 GPU 纹理。截图、测试或离线任务才读回 |
| 释放 | 等相应 GPU 工作完成，回收管线、图像、缓冲区与会话 |

原生示例为了让命令行直接得到 PNG，每次进程启动都会创建设备并等待绘制完成。不要把启动一次进程的时间当成持续渲染的帧时间，也不要在游戏循环里反复启动命令行。

## 排错

| 现象 | 检查方法 |
|---|---|
| `compile` 后没有图片 | 运行 `ffgpu run examples/ball.ff -o out/ball.png` 直接出图，或者把输出目录传给独立宿主 |
| `Missing shader` | 打开清单，确认导出时包含当前目标。Metal 看 `entry`，OpenGL 看 `samplers` |
| 修改 `.ff` 后独立程序没有变化 | 重新 `compile` 到新目录，确认宿主传入的路径正确 |
| 画面上下颠倒、偏色或遮挡错误 | 检查 Y 翻转次数、RGBA/BGRA、sRGB 自动转换、列主序矩阵、深度清除值和 `depth_write` |
| 模型有形状却没有材质 | 对照每个 `draw.textures`，检查实际绑定号、各自宽高和文件长度 |
| 找不到 `program.dx12` 或 `scene.dx12` | 用 `-t d3d --dxc dxc` 重新编译。旧版导出包需要重新生成索引 |
| Vulkan 找不到设备 | 包内用 `scripts/ffgpu-vulkan`。源码构建检查 SDK、Loader、ICD 与 `moltenvk` 特性 |
| 浏览器加载失败 | 用 localhost 提供整个目录，检查开发者工具中清单、WGSL 和二进制请求。单文件 `view` 可离线打开 |
| 要确认多个后端输出一致 | 看[验证步骤](validation.zh.md)，按像素与深度容差对比。PNG 压缩方式不同会导致文件哈希不同 |

更多示例见 [3D 场景](scene.zh.md)、[图片处理](rendering.zh.md)、[张量语言](language.zh.md) 和 [C、Rust、JS 接入](integration.zh.md)。
