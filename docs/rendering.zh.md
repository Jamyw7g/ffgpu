# 图片渲染

[English](rendering.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

[图片程序的原生加载示例](backends.zh.md#图片程序) 演示 Metal 生成日落、OpenGL 读取图片并绘制玻璃球，以及 WebGPU 纹理复用。

要给 3D 场景添加后处理，请参阅[纹理直接接入滤镜](scene.zh.md#直接把-3d-输出传给-2d-滤镜)。可以在同一设备上复用渲染结果。

一段图片程序计算当前像素的颜色。FFGPU 为所有像素执行同一段表达式，最后一行决定画面。`image` 代表当前位置的输入颜色，`u` 和 `v` 分别沿画面向右、向下增加。

| 用公式绘制的 [山湖日落](../examples/sunset.ff) | 读取左图后执行 [玻璃球](../examples/lens.ff) |
|---|---|
| ![山湖日落](sunset.png) | ![玻璃球折射](lens.png) |

## 从第一张图开始

在项目根目录运行。源码包先执行 `cargo build --release --locked`。macOS 二进制包已包含可执行文件，`out/ffgpu-render.html` 可以直接打开。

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

`eval` 接收表达式，`run` 接收源文件。`-i` 等价于 `--input`，`-o` 指定 PNG 文件，默认 `render.png`。把上面的 `-i` 路径换成自己的 PNG、JPEG 或 WebP 文件即可。支持静态图片，读取时应用解码器提供的方向信息。输出不会沿用原文件的 EXIF 等元数据。命令行拒绝直接覆盖输入路径。

宽高各为 1 到 16,384 像素。同时受设备纹理上限、内存和显存限制。默认跟随首张输入图，无输入时为 1280×720。`--size` 会将整张输入图拉伸到指定大小。要保持比例，请指定同宽高比。程序最多引用两张图，`-i` 按编译后仍在使用的输入名顺序传入。只有 `image2` 被用到时，只传一次 `-i`。可先用 `check` 查看实际输入。

## 尺寸与抗锯齿

`ffgpu run examples/portrait.ff -i out/sunset.png --aa 4 -o out/portrait.png` 可以改善圆形遮罩边缘。二维默认每个像素采样一次。`--aa 4` 和 `--aa 16` 在片元表达式里分别计算 2×2 和 4×4 个子样本，按透明度合成。`shift` 的单位仍为输出像素。采样开销增加，但无需扩大中间纹理，单边上限仍为 16,384。导出清单的 `samples_per_pixel` 记录采样数，宿主按单采样全屏三角形绘制即可。处理已有位图时，源图里丢失的细节无法通过增加采样恢复。

## 写一个滤镜

[双色调滤镜](../examples/poster.ff) 把亮度映射到深青和浅金之间。也可以用 Unicode 变量名。

```ff
ink = rgb8(12, 36, 61)
light = rgb8(255, 222, 148)
tone = smoothstep(0.04, 0.91, luma(image))
opacity(mix(ink, light, tone), alpha(image))
```

[墨线](../examples/ink.ff) 用边缘强度作为混色权重。[图层示例](../examples/layers.ff) 把第二张图的圆形区域叠到第一张图上。也可以完全用公式绘图。

```ff
sky = mix(rgb8(26, 42, 92), rgb8(255, 157, 119), v)
sun = opacity(rgb8(255, 238, 161), circle(.62, .41, .13))
over(sun, sky)
```

## 坐标、颜色与函数

| 写法 | 规则 |
|---|---|
| `width`、`height` | 输出画布的像素宽高 |
| `x`、`y` | 像素中心，左上角为 `(0.5, 0.5)` |
| `u`、`v` | `x / width`、`y / height`，范围在 0 和 1 之间 |
| `image`、`image2` | 对应输入在当前坐标的直通 RGBA 颜色 |
| `rgb(r,g,b)`、`rgba(r,g,b,a)` | 分量通常在 0 到 1 之间，省略透明度时为 1 |
| `rgb8`、`rgba8` | 按 0 到 255 书写，各分量除以 255 |
| `red(c)`、`green(c)`、`blue(c)`、`alpha(c)` | 提取单个标量通道 |
| `gray(c)`、`luma(c)` | 前者是保留透明度的灰度颜色。后者返回标量 `0.2126*r + 0.7152*g + 0.0722*b` |
| `invert(c)`、`opacity(c,t)` | 反转 RGB 并保留透明度，或把透明度乘以 `t` |
| `over(foreground, background)` | 前景覆盖背景，按源覆盖公式合成直通颜色。合成透明度为零时输出黑色透明像素 |
| `mix(a,b,t)` | `a + (b-a)*t`，不会自动限制权重。可对颜色或标量使用 |
| `smoothstep(lo,hi,t)` | 先归一化并截到 0 到 1，再做三次平滑插值。两个边界必须不同 |
| `circle(cx,cy,r)` | 圆形覆盖率。中心用归一化坐标，半径以画布高度为单位，宽屏中圆仍是正圆 |
| `rect(left,top,right,bottom)` | 归一化坐标的矩形覆盖率。圆和矩形边界都用约一个像素的平滑过渡 |
| `sample(image,s,t)` | 按归一化坐标读取原始纹理。水平翻转可写 `sample(image,1-u,v)`，第一个参数须指向原始输入 |
| `shift(expr,dy,dx)` | 在输出画布上偏移整数个像素再计算表达式。先行后列，常量范围为 −16,384 到 16,384，越界取边缘 |
| `blur(expr)`、`sharpen(expr)` | 3×3 二项式模糊，核为 `[1,2,1]` 的外积除以 16。锐化为原值加原值与模糊值之差，保留原透明度 |
| `edges(expr)` | Sobel 梯度幅值，水平和垂直响应分别除以 4。颜色按亮度乘透明度计算，返回标量 |
| `length(a,b)`、`fract(x)`、`noise(x,y)` | 二维向量长度、小数部分、按整数格点平滑插值的确定性噪声。噪声坐标限制在 ±2²⁴ |

- 标量输出会成为不透明灰度。颜色有四个 `f32` 分量，标量与颜色一起运算时会广播到 RGBA 四个通道。只改 RGB 时可用 `rgba(red(c)*k,green(c)*k,blue(c)*k,alpha(c))`。
- 支持 `+ - * /`、比较、`where`、`clamp`、`min max abs relu sqrt exp log tanh sigmoid sin cos floor ceil`。`where` 两边都会求值，请保证中间结果有限。图片程序不声明 `input(...)`，不使用张量数组、矩阵乘法或归约。
- 输入和输出采用每通道 8 位的非预乘 RGBA。直接按编码后的分量运算，没有自动线性光转换、ICC 色彩管理或 HDR 输出。颜色写出时截到 0 到 1。与输出同尺寸的直接读取保留透明像素的 RGB。缩放和任意坐标采样采用边缘钳制与双线性插值，插值和模糊先按透明度加权，再恢复直通颜色，避免透明边缘漏色。
- 译码、PNG 编码和文件操作在 CPU 完成。GPU 上执行一个全屏三角形绘制，程序的像素表达式融合在片元阶段。`shift`、`blur` 和 `edges` 能嵌套，编译器按相邻坐标展开并复用相同子表达式。多层邻域操作会放大表达式图。上限为 8192 个节点、深度 128，过大时可分次渲染。文件中转会量化到 RGBA8。
- `render` 面向 2D 图片绘制和处理，顶点着色器由编译器提供。使用 [`scene` 模式](scene.zh.md) 可以载入 3D 网格、添加材质与光源、通过深度测试处理遮挡，并自定义顶点和片元阶段。

## 五目标编译

```sh
target/release/ffgpu check examples/lens.ff --size 1920x1080
target/release/ffgpu compile examples/lens.ff --size 1920x1080 -o out/lens-shaders
target/release/ffgpu compile examples/lens.ff -t d3d --dxc dxc -o out/lens-d3d
```

离线编译只需要程序和输出尺寸。`manifest.json` 的 `kind` 为 `render`，记录每个纹理的名字、绑定点、两个阶段的实际入口名和绘制参数。每个目标包含 `picture.vert` 和 `picture.frag` 两个阶段，文件后缀随目标变化。读取 `stages[].shaders[].entry`，不要猜测入口名。使用全尺寸视口，禁用混合、剔除、深度和多重采样，画 3 个顶点、1 个实例，首顶点为 0，不需顶点缓冲。片元目标为 RGBA8 UNORM，避免对已编码颜色再做一次 sRGB 转换。

| 后端 | 图形资源约定 |
|---|---|
| OpenGL 4.1 | `.vert` 和 `.frag` 是 GLSL 4.10。按片元 `samplers` 中的单元编号和 uniform 名称调用 `glUniform1i`。RGBA8 纹理须完整，可将缩小过滤设为 `GL_NEAREST`。上传数据第 0 行和 `glReadPixels` 读回的第 0 行都对应图片上沿。直接画到默认窗口时按窗口坐标系处理 Y 翻转 |
| Vulkan | `.spv` 为 SPIR-V。描述符集 0，`VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE`，片元可见。准备适当布局和读写屏障。仅使用整数纹理读取，无独立采样器 |
| D3D12 | `.hlsl` 输入是 `Texture2D`，使用 `tN, space0`。DXC 配置 `-HV 2018` 配合 `vs_6_0` 或 `ps_6_0`。命令行给出 `--dxc` 时另附两个 `.dxil` 文件 |
| Metal | `.metal` 使用 MSL 2.2。按 `binding` 作为 `setFragmentTexture:atIndex:` 的索引。两个阶段可以在不同的库中有相同入口名 |
| WebGPU | `.wgsl` 使用绑定组 0，输入为 `texture_2d<f32>`，输出为 `rgba8unorm`。可以使用自动管线布局 |

[原生测试宿主](../tests/render_hosts.mm)、[Vulkan 宿主](../examples/native/vulkan_picture.hpp) 和 [WebGPU 加载器](../runtime/render.mjs) 展示了实际绑定过程。macOS 上 `--device opengl` 走 CGL 4.1，可直接绘制图片和场景。`ffgpu info --backend opengl` 可以查询当前设备的渲染尺寸上限。其他原生 GPU 通过 wgpu 选择，取决于系统和构建选项。

## 应用内使用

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

`session.upload` 更新同尺寸输入，保留原有渲染管线。`draw` 返回 GPU 上的输出纹理，后续程序可以使用 `gpu.device()` 和 `gpu.queue()` 在同一设备上继续处理。`run` 额外读回紧密排列的 RGBA8。`p.render_cpu(&images)` 可在无 GPU 的机器上运行。`prepare_render_with_options` 接受 `Options` 控制验证、选优和缓存。

### C 与 C++

[头文件](../include/ffgpu.h) 的 `FFImage` 使用紧密排列、自上而下的 RGBA8 字节。创建和更新时均复制数据。`ffgpu_renderer_create` 接收程序、输出宽高、输入数组、张数和设备名。`ffgpu_render` 读回 `width * height * 4` 字节。`ffgpu_render_png` 直接生成 PNG 文件。`ffgpu_renderer_write` 可替换同尺寸输入。用完调用 `ffgpu_renderer_free`。失败时用 `ffgpu_error()` 获取线程局部错误。每个渲染器同一时间只允许一个调用者。

[示例](../examples/render.cpp) 将一段程序生成的内存图片传给第二段程序，并保存带透明度的图标。macOS 下可这样构建。

```sh
clang++ -std=c++17 -Iinclude examples/render.cpp -Ltarget/release -lffgpu -Wl,-rpath,@executable_path/release -o target/render-example
target/render-example out/badge.png auto
```

### WebGPU

运行 `node scripts/preview.mjs` 创建独立的 `out/ffgpu-render.html`。默认画布为 1920×1080，文件包含六个已编译程序和 CPU 样图，无外部脚本或网络请求。浏览器提供 WebGPU 时可替换图片、对比效果和下载 PNG。导入的图片会居中裁切。没有 WebGPU 时显示离线样图，不能导入新图。要处理原始尺寸，使用命令行的 `render`。

自己的网页也可以直接加载导出包。以下代码假设通过支持 WebGPU 的页面加载模块和清单，`canvas` 是页面中的画布。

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

输入也可以是同一设备的 `GPUTexture`。省略目标纹理时 `draw` 返回会话持有的纹理。`await lens.run({image})` 返回紧密排列的 RGBA 字节，适合透明 PNG 导出。通过 `lens.destroy()` 释放会话资源。应用负责释放自行传入的纹理。

## 自动选优与计时

```sh
target/release/ffgpu run examples/lens.ff -i out/sunset.png --device gpu --verify --bench 21 --json -o out/lens.png
node scripts/render_benchmark.mjs metal > out/render-benchmark.json
```

通用采样方案 `generic` 根据纹理尺寸选择直接读取或双线性采样。`sized` 在运行时按输入尺寸生成专用代码，移除尺寸判断，同尺寸纹理可直接按整数坐标读取。无输入的程序只有一份绘制代码。离线导出使用通用采样，可适配不同输入尺寸。

- `--tune auto` 默认先读缓存。有输入纹理且输出为 65,536 到 16,777,216 个像素时，缓存未命中会实测两个方案。其他尺寸默认按已知尺寸生成代码，减少额外读回。`off` 始终优先使用尺寸特化，`baseline` 强制使用通用采样。`refresh` 重新实测，`--bench` 默认选用此模式。
- 候选共享输入和输出纹理。先对比 RGBA 像素，再各预热 3 次，轮换测量顺序，选通过检查且绘制耗时中位数最短的方案。默认各测 7 轮。`--verify` 用 CPU 作为参考，允许每个通道最大差值 2/255。未指定时搜索以首个可执行的 GPU 方案为参考。缓存键包含设备信息、编译器版本、着色器和各纹理尺寸，`--no-cache` 可关闭读写。
- `--bench N` 对获选方案单独预热 3 次，再测 N 轮完整绘制。优先使用 GPU 时间戳，缺少支持时测命令提交到队列同步的时间。`--json` 会给出独立的解码、会话准备、一次绘制含读回、PNG 写入时间。准备阶段可能包含编译、上传、调优和 CPU 校验。
- 这套搜索只在提供的合法候选内选择。输入内容、温度、频率和其他负载都会影响结果。离线导出与浏览器预览不会继承某台机器的实测选择。

### Apple M4 Pro 上的一次记录

Metal，release 构建，开启 CPU 逐像素校验和 21 轮 GPU 时间戳测量，关闭调优缓存。下面的前两列时间来自同一轮候选比较，第三列为选中后单独复测。全部示例最大通道差为 1/255。[完整 JSON](render-m4-pro.json) 含参数、时间范围与各阶段开销。

| 示例 | 通用 µs | 尺寸特化 µs | 获选后复测 µs | 单次绘制含读回 ms | PNG 写入 ms |
|---|---:|---:|---:|---:|---:|
| 日落 1920×1080 | 只有一个方案 | — | 1180.21 | 4.13 | 14.94 |
| 玻璃球 1920×1080 | 279.25 | 274.21 | 207.08 | 0.90 | 13.18 |
| 双色调 1920×1080 | 111.88 | 107.54 | 25.83 | 0.81 | 13.96 |
| 模糊 1920×1080 | 126.33 | 109.29 | 83.33 | 0.80 | 14.62 |
| 墨线 1920×1080 | 419.96 | 357.00 | 79.83 | 0.85 | 6.14 |
| 双图叠加 960×540 | 35.04 | 31.92 | 30.96 | 0.36 | 2.83 |

单次复测与选优阶段存在明显波动，不能用不同轮次的数字推算加速比。以玻璃球为例，本次解码另用 13.05 ms，含验证和选优的准备阶段为 230.67 ms。连续渲染宜复用会话，界面展示宜直接用纹理，减少读回和编码。
