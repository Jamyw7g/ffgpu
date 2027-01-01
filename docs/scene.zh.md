# FFGPU 3D 渲染

[English](scene.md) · **简体中文** · [文档目录](README.zh.md) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

[五个后端的独立加载示例](backends.zh.md) 用同一场景展示从编译、资源绑定到出图的完整流程。

在项目根目录执行下面任意一条命令。第一条只需要一个模型文件，第二条不需要外部素材。源码版先运行 `cargo build --release --locked`。

```sh
target/release/ffgpu run examples/models/vase.glb -o out/vase.png
target/release/ffgpu eval 'draw(sphere(), rgb8(255,114,47))' -o out/ball.png
target/release/ffgpu run examples/studio.ff --size 1440x864 -o out/studio.png --depth-out out/depth.png --depth-raw out/z.f32
```

| [山海 · 场景源文件](../examples/studio.ff) | 同一帧的深度缓冲 |
|---|---|
| ![彩釉花瓶、陶环和金属球](studio.png) | ![近亮远暗的深度预览](studio-depth.png) |

上图是 Metal 的实际输出。9 次索引绘制，共 93,682 个三角形。每个输出像素有 4 个子样本，最后一次全屏绘制合成颜色与深度。花瓶的图案用 [2D 程序](../examples/models/glaze.ff) 生成，再嵌入 [GLB 模型](../examples/models/vase.glb)。地面的接触阴影由示例中的片元表达式绘制，位置随示例布局指定。引擎尚未自动生成阴影贴图。

## 一条命令生成可交互网页

```sh
target/release/ffgpu view examples/models/vase.glb -o out/vase.html
target/release/ffgpu view examples/studio.ff examples/wave.ff examples/boat.ff --time .75 --size 960x540 -o out/collection.html
```

`view` 默认输出 `out/scene.html`，绘制尺寸为 1920×1152，默认 4 次采样。可以把生成的 HTML 单独复制到其他目录。编译器会打包场景源码、经过预处理的网格与贴图、WebGPU 着色器及 CPU 参考帧。直接传入模型时，会显示对应的单行 `draw` 表达式。使用 `time` 的着色器会显示播放按钮。生成网页不需要本机 GPU 或 Node.js。若准备分享，请确认包内源码和模型可以公开。

想查看随附的六个例子，打开二进制包的 `out/ffgpu-scene.html`。源码版可以用 `node scripts/scene_preview.mjs` 生成。页面内嵌六组场景、着色器、模型和颜色、深度、线稿三种参考图，无需访问服务器。浏览器提供 WebGPU 和 gzip 解压接口时支持旋转视角、透视缩放、播放动态示例和保存当前帧。否则显示 CPU 光栅器的参考图。

## 从一行到一个场景

下面的 `.ff` 片段都以 [examples](../examples) 为素材目录。文件里的相对路径从文件所在目录开始，命令行 `-e` 以当前目录为准。

```ff
draw("models/vase.glb")
```

默认会将模型包围盒居中，最大边缩放到 2 个场景单位。省略材质会使用文件内的材质与贴图。换成自己的模型时可直接给 `run` 传 `.obj`、`.gltf` 或 `.glb`，也可以把模型保存在变量中多次绘制。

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

`draw` 的第一个参数是模型或模型路径。第二个可选参数接受 `material(...)`、颜色向量或灰度值，指定后替换这次绘制的所有子材质。`scale` 支持标量和三维向量，分量不能为零。先缩放，再依次绕 X、Y、Z 旋转，最后按 `at` 平移。`rotate=[0,30,0]` 中的角度用度数。重复使用网格能共享几何数据，每次绘制仍能独立指定变换和着色器。

### 几何体和文件

| 表达式 | 含义 |
|---|---|
| `sphere(radius=1, segments=64)` | 球。分段数范围为 6 到 512 |
| `cube(size=1.5, bevel=0)` | 立方体。`bevel` 是圆角半径，圆角默认 5 段，可用 `segments` 调整 |
| `plane(size=5, segments=1)` | XZ 平面。顶点位移时可用 `plane(3, 128)` 增加网格密度 |
| `torus(radius=.8, tube=.25, segments=80)` | 绕 Y 轴的圆环，`tube` 是管半径 |
| `cylinder(radius=.75, height=1.5, segments=64)` | 轴线沿 Y 的圆柱。`top` 改变顶面半径，`cone()` 默认顶面半径为零 |
| `triangle(a,b,c)` | 三个局部三维坐标组成的三角形 |
| `model("models/skiff.obj", fit=0)` | 使用文件原始尺度、原点和节点变换。`fit` 大于零时先按整个模型的包围盒居中和等比缩放 |

- [OBJ 示例](../examples/boat.ff) 支持位置、UV、法线、负索引、三角形及可扇形拆分的凸多边形。读取 `mtllib` 和 `usemtl`。MTL 处理 `Kd`、`Ke`、`d`、`Tr`、`Ns`、`Pr`、`Pm`、`map_Kd`、`map_Ke` 和 `norm`。贴图行直接写文件名。OBJ 的 V 坐标在导入时翻转。
- [glTF 示例](../examples/tiles.ff) 读取默认场景，没有指定时用第一场景。支持静态节点层级、网格实例、三角形列表、条带和扇形，允许有索引或无索引。支持本地文件、base64 数据和 GLB 内嵌数据。读取金属度与粗糙度材质、顶点色、法线、切线、遮蔽、自发光、三种透明模式和 `KHR_materials_unlit`。缺失的法线、切线可由几何数据补全。
- 模型引用的外部资源须位于对应的模型或材质目录内。导入器不访问网络。贴图支持 PNG、JPEG、WebP。当前只采样 `TEXCOORD_0`，固定为重复寻址、双线性过滤、零级纹理。glTF 的独立采样器、动画播放、骨骼蒙皮、形变权重、稀疏访问器与压缩网格尚未实现。建议把动态或压缩资源预处理为静态、未压缩的三角形网格。
- 场景上限为 4,096 次绘制、400 万个载入顶点和 1,200 万个提交索引。单边像素数为 1 到 16,384，已解码纹理合计不超过 256 MiB。实际可用容量还受设备限制。

### 相机和光源

默认使用右手空间，Y 轴朝上。默认镜头相当于 `camera([2.4,1.6,4], [0,0,0], fov=38, near=.05, far=200, up=[0,1,0])`。`fov` 是垂直视场角，单位为度。`ortho=3` 切换为正交投影，垂直可见范围为 3 个场景单位。宽度根据输出宽高比自动计算。`near` 必须大于零且小于 `far`。

`background(rgb8(15,29,46))` 设置清屏颜色，也可传 RGBA。`ambient(.35)` 设置环境光，可改成 RGB 向量。最多放置 8 个直接光源。

| 写法 | 光照 |
|---|---|
| `sun([-.6,1,.8], power=3, color=[1,1,1])` | 平行光。向量从表面指向光源，会自动归一化 |
| `point([1,2,1], power=14, color=[1,.8,.5])` | 点光源。位置为世界坐标，照度按距离的平方衰减 |

没有显式光源时自动补一盏暖色平行光。需要只有环境光时可写 `sun(power=0)`。相机、背景、深度开关和灯光对整个场景生效。它们及材质和几何参数在编译时确定。运行时可更新相机位置、目标和时间。

### 材质与颜色

```ff
tile = material(texture="models/pattern.png",
                normal_map="models/normal.png", orm="models/orm.png",
                metal=.8, rough=.65)
draw(cube(1.6, bevel=.12), tile, rotate=[8, 24, 0])
```

`material` 的第一个参数是基础色，默认白色。裸几何体的默认材质为浅灰蓝。`metal` 默认 0，`rough` 默认 .43。两个系数均取 0 到 1。`orm` 的 R 是环境遮蔽，G 和 B 分别乘以 `rough`、`metal`。需要直接使用贴图里的粗糙度和金属度时将两个系数都设为 1。`normal_map` 提供切线空间法线。`emission` 提供线性自发光强度。`unlit=true` 则直接使用基础色。

颜色参数、基础色纹理和自发光贴图按 sRGB 解码，顶点色与灯光按线性值使用。光照计算采用 GGX 微表面分布和 Schlick 近似，粗糙度下限为 .09。`shaded` 和 `base` 是已编码的 RGB，`sample` 返回纹理中直接采样的 RGBA。片元输出钳制到 0 到 1，写入 RGBA8 UNORM。透明混合直接在该目标的编码值上执行。抗锯齿使用超采样（SSAA）。当前没有 MSAA、HDR 输出或色调映射。

## 自定义顶点与片元

顶点阶段改变位置和法线，片元阶段控制每个覆盖像素的颜色。只写需要调整的部分，其他部分沿用默认管线。下面这个小程序让平面起伏，并把波峰高度插值给片元阶段。

```ff
p = 5*x + 2*z - 2.4*time
wave = .2*sin(p)
vertex = position + [0, wave, 0]
tint = mix(rgb8(20, 72, 192), rgb8(63, 241, 207), varying.x)
fragment = tint * shaded
draw(plane(3.3, 128), [1,1,1],
     normal=[-cos(p), 1, -.4*cos(p)], varying=.5 + 2.5*wave)
```

用 `--time .6` 指定时间，单位为秒。幅度是 .2，所以 `.5 + 2.5*wave` 在 0 和 1 之间。法线使用波面两个方向的斜率，随顶点一起变化。参阅[带网格线的完整例子](../examples/wave.ff)。

顶层的 `vertex` 和 `fragment` 供后续绘制使用。也可以只对本次绘制给出 `vertex=`、`fragment=`，这两个参数优先。下面直接给出齐次裁剪坐标，并丢弃圆孔内的片元。

```ff
tri = triangle([-.84,-.8,.38], [.84,-.8,.38], [0,.85,.38])
draw(tri, vertex=vec4(position,1), varying=uv,
     fragment=[varying.xy, 1-depth],
     discard=length(varying.xy-.5) < .105)
```

| 表达式或参数 | 约定 |
|---|---|
| `vertex` 返回 3 个分量 | 局部空间的变形后位置。引擎应用模型、视图、投影矩阵，片元中的 `position`、`world` 随之变化 |
| `vertex` 返回 4 个分量 | 直接作为裁剪坐标。可写 `project(p)` 获得默认投影。此时片元中的局部与世界位置仍由原始顶点计算。需要额外的变形坐标可通过 `varying` 传递 |
| `normal=` | 顶点阶段的局部三维法线，使用逆转置矩阵变换。不指定时沿用网格法线 |
| `varying=` | 一组 1 到 4 分量的自定义顶点值，补零到 4 分量并做透视校正插值。在片元中用 `varying.x` 或 `varying.xyz` 等读取 |
| `fragment` 返回 1、3 或 4 个分量 | 分别为灰度、RGB 和 RGBA。灰度和 RGB 沿用材质透明度。默认输出 `shaded` |
| `discard=` | 片元表达式结果非零就丢弃，同时跳过颜色和深度写入 |
| `write_depth=` | 单次绘制是否更新深度缓冲。只读深度适用于透明表面 |

### 可用变量和函数

| 可用位置 | 名称与含义 |
|---|---|
| 两个阶段 | `position`、`x y z` 是局部位置和分量。`uv`、`u v` 是纹理坐标和分量。`color` 是顶点 RGBA。`eye` 是相机世界坐标。还有 `time`、`width`、`height`、`pi`、`true`、`false` |
| 顶点 | `normal` 为局部法线。`project(vec3)` 返回四维齐次坐标，满足 `-w ≤ x,y ≤ w`、`0 ≤ z ≤ w` 的位置在视锥内 |
| 片元 | `world` 是世界位置。`normal` 是已应用法线贴图的世界法线。`view` 指向相机，正交投影时为固定方向。`base` 是基础色，`alpha` 为透明度，`shaded` 是内置光照结果。`depth` 是当前片元的设备深度。`varying` 是自定义插值向量 |
| 片元取样 | `sample(uv)` 或 `sample(u,v)` 读取基础色贴图，原点在左上。需要材质提供基础色纹理。参阅[动态采样和轮廓光](../examples/paint.ff) |

支持 `[x,y,z]`、`[uv,1]`、`vec2/vec3/vec4`、`rgb/rgba`、`rgb8/rgba8`。后两种 8 位构造函数把所有分量除以 255。可用 `.xy`、`.zyx`、`.rgb`、`.a` 重排和提取分量。算术与比较逐分量计算，标量可自动扩展。比较返回 0 或 1。

- 算术与选择有 `+ - * /`、`< <= > >= == !=`、`abs`、`sign`、`min`、`max`、`pow`、`sqrt`、`exp`、`log`、`floor`、`ceil`、`fract`、`sin`、`cos`、`tan`。三角函数使用弧度。
- `clamp(x,lo,hi)`、`saturate(x)`、`step(edge,x)`、`smoothstep(lo,hi,x)`、`mix(a,b,t)`、`where(condition,a,b)` 用于限幅、插值和条件选择。`where` 的两个输入都可能求值，避免在任一分支中除零。
- 向量函数有 `dot`、`cross`、`normalize`、`length`、`distance`、`reflect`。`cross` 要求三维向量。着色器使用有限的 32 位浮点数。避免把浮点相等比较或不连续函数用作需要跨设备逐像素一致的边界条件。
- 编译器检查维度和可用阶段。表达式图最多 16,384 个节点、深度 128。目前着色器由表达式组成，尚无用户循环、自定义显存写入、任意顶点布局和多渲染目标。

## 深度、透明和遮挡

[深度示例](../examples/depth.ff) 先画前方的红色三角形，再画后方的蓝色三角形。把第一行的 `depth(true)` 改为 `depth(false)`，后画的蓝色三角形就能覆盖中心。

- 默认启用 D32F，清屏深度 1，比较方式为严格小于。不透明表面默认测试并写入深度。`depth(false)` 全局改为始终通过且关闭深度写入。`write_depth=false` 只关闭该次绘制的写入。
- `material(alpha=.5)` 默认启用透明混合，使用直通 Alpha。仅贴图或自定义片元含透明度时显式写 `blend=true`。`cutoff=.5` 表示丢弃低于阈值的材质透明度，其余表面按不透明处理。`cutoff` 默认 0。自定义四分量片元可改写输出 Alpha，混合状态仍由材质确定。
- 先按源码顺序画不透明物体，再按变换后的包围盒中心沿视线从远到近稳定排序[透明物体](../examples/transparency.ff)。透明物体默认读取深度且不写入。相机更新会重新排序。交叉透明面、强顶点位移和同一网格内部的透明三角形可能需要手动拆分。
- `--depth-out` 将当前帧中写入的深度拉伸到灰度 35 到 255，近处较亮，未写入区域为黑色。`--depth-raw` 直接保存 `.f32` 或 `.bin`，每像素一个小端 f32，行优先、首行在顶部，无文件头和额外行间距。
- 设备深度 `z` 在 0 到 1 之间。使用默认投影时，透视相机沿观察轴的正距离为 `near*far / (far - z*(far-near))`，正交相机为 `near + z*(far-near)`。自定义四维裁剪位置可改变这项映射。

## 尺寸与抗锯齿

过去的 8,192 是程序写死的单边上限，和 [WebGPU 默认的二维纹理上限](https://www.w3.org/TR/webgpu/#limits)相同。现在编译器接受每边 1 到 16,384 像素。执行前还会检查设备的纹理尺寸、缓冲区容量等限制。`ffgpu info` 可以查看原生设备信息。WebGPU 可用[图片模块](../runtime/render.mjs)的 `requestGraphicsDevice(adapter)` 按需申请更大的限额。16,384×16,384 的单张 RGBA8 就需要 1 GiB，深度、临时纹理和读回另计。

锯齿来自斜边或细线在一个像素中只取一个样本。旧预览固定在 1120×672，放大后更明显。提高允许的最大尺寸不会改变小图的采样质量。`--aa` 可以保持输出尺寸，同时提高每个像素的采样数。

| 参数 | 每个像素的采样 | 最大输出单边 |
|---|---|---|
| `--aa 1` | 1 次 | 16,384 |
| `--aa 4` | 2×2 | 8,192 |
| `--aa 16` | 4×4 | 4,096 |

`run`、`compile`、`view`、`scene` 和高层 `Program` 默认对单边不超过 4,096 且总像素数不超过 8,388,608 的场景使用 4 次采样，更大时使用 1 次。`Scene::compile` 及旧的 C 场景接口默认单采样，Rust 可调用 `scene.set_aa(4)?`。这里使用超采样抗锯齿，开销随内部像素数量增长。图形 API 的附件仍用单采样。

```sh
target/release/ffgpu run examples/studio.ff --size 1920x1152 --aa 4 -o out/smooth.png
target/release/ffgpu compile examples/studio.ff --size 1920x1152 --aa 4 -t all -o out/smooth
target/release/ffgpu run examples/studio.ff --size 16384x9830 --aa 1 -o out/large.png
```

导出包里的 `samples_per_pixel` 是最终像素的采样数。`resolve` 为空时直接绘制到 `output`。否则第一遍按 `resolve.width` 和 `resolve.height` 绘制到可采样的 RGBA8 和 D32F 纹理。第二遍使用 `resolve.stages` 指定的着色器，按 `color_binding` 和 `depth_binding` 绑定两张纹理，在最终输出尺寸画一个全屏三角形，关闭混合，深度比较用 `always` 并允许写入。颜色按透明度加权，深度取最近的子样本。换 API 时两遍之间须保证写入对采样可见。五种[独立宿主示例](backends.zh.md)都处理这一分支。


## 编译到五个后端

```sh
target/release/ffgpu check examples/studio.ff --json
target/release/ffgpu compile examples/studio.ff --size 1280x768 --variants -o out/studio-shaders
target/release/ffgpu compile examples/paint.ff --time .5 -t d3d --dxc dxc -o out/paint-dx12
target/release/ffgpu compile examples/wave.ff -t webgpu --variants -o out/wave-web
```

不指定 `-t` 时生成五个目标。`--dxc` 需要传入外部 DXC 可执行程序的位置，没有它时 D3D 仍会得到 HLSL。有 DXC 时还会写出供[独立 D3D12 宿主](../examples/native/d3d12.cpp)使用的 `program.dx12` 和 `scene.dx12` 资源索引。还会写入 `generic.dx12`。没有通用变体时，这个索引指向主着色器。加 `--cpp studio` 还能[生成原生绘制代码](native-code.zh.md#3d-场景)。输出目录可独立使用，无需再解析原模型或加载 `.ff` 文件。`manifest.json` 的 `kind` 为 `scene`、`version` 为 1。`animated` 表示有实际使用 `time` 的着色器，`time` 是导出时的秒数。按 `draws` 数组的顺序绘制，依据 `mesh` 和 `program` 选择网格与着色器对。取 `programs[i].stages[j].shaders` 中对应目标的 `file`、`entry` 和可选 `binary`。有 `--variants` 时，代码有差异的程序还包含 `generic.stages`。

| 目标 | 阶段文件 | 宿主约定 |
|---|---|---|
| OpenGL | GLSL 4.10 的 `.vert`、`.frag` | 顶点属性位置 0 到 4。把活动的两个阶段常量块都绑定至 0。依据清单 `samplers` 中的名字设置纹理单元，上传原始图像，不翻转。代码已对 Y 和 Z 做适配，离屏 `glReadPixels` 得到的第一行就是图像顶部 |
| Vulkan | SPIR-V 1.0 的 `.vert.spv`、`.frag.spv` | set 0 的 binding 0 绑定 uniform buffer。其余用 `SAMPLED_IMAGE`。视口高度为正，深度范围 0 到 1 |
| D3D12 | HLSL 2018 的 `.hlsl`，可附 `.dxil` | 输入语义 `LOC0` 到 `LOC4`。常量 `b0`，贴图 `t1` 到 `t5`，space 0。DXC 使用 `vs_6_0` 和 `ps_6_0`。按 256 字节对齐常量，单次分配可取 768 字节 |
| Metal | MSL 2.2 的 `.metal` | 常量缓冲 0，顶点数据缓冲 1。用顶点描述符指定 5 个属性和步长。片元纹理索引与清单的 `binding` 相同 |
| WebGPU | WGSL 的 `.wgsl` | group 0 绑定常量 0 和各张实际使用的纹理。可直接使用 [scene.mjs](../runtime/scene.mjs) |

所有网格均为三角形列表，32 位无符号索引，不剔除背面。`geometry.samples` 描述附件采样数，`samples_per_pixel` 描述输出像素采样数。每个顶点 64 字节，属性按 `position.xyz`、`normal.xyz`、`uv.xy`、`color.rgba`、`tangent.xyzw` 排列，偏移 0、12、24、32、48，分量均为小端 f32。切线的 w 表示方向符号。

每次绘制各有 560 字节常量，矩阵按列存储。清单的 `uniform.offsets` 列出模型矩阵、法线矩阵、视图投影、眼睛位置、时间、材质和灯光等字段。两阶段都可以访问常量。贴图为未压缩、逐行紧密排列的 RGBA8 UNORM，资源槽 1 到 5 依次为基础色、金属度与粗糙度、法线、自发光、环境遮蔽。着色器直接读取四个纹素并插值，无需单独绑定采样器。按每次绘制的 `textures` 绑定使用的槽位。

颜色目标为 RGBA8 UNORM，深度为 D32F。每帧按 `output.clear` 和 `depth.clear` 清除一次，使用 `depth.compare`，每次按 `depth_write` 与 `blend` 开关设置写入和混合。透明表面颜色因子为 `src-alpha` 和 `one-minus-src-alpha`，Alpha 因子为 `one` 和 `one-minus-src-alpha`。导出的原始深度数据始终是 0 到 1 的设备深度。

## 接入应用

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

`Scene::compile(source, root, width, height)` 支持内存源码，`Scene::render_cpu()` 返回相同格式的 `Frame`。`NativeScene::new_with_options` 可以控制设备选优和校验。需要指定 macOS 原生 OpenGL 时选择 `Backend::Opengl`。

需要保留数据在 GPU 上时，使用 `Gpu::open(Backend::Auto)?.prepare_scene(&scene)?` 获得特化的 `SceneSession`。调用 `draw()` 提交绘制，`color()` 和 `depth()` 可供后续 GPU 操作复用。也能用 `encode(&mut encoder)` 录入同一设备的命令编码器。需要 CPU 像素时才调用 `run()`，它会再绘制并读回。建议只创建一次会话，在帧循环中更新相机和时间。

### 直接把 3D 输出传给 2D 滤镜

[scene_filter.rs](../examples/scene_filter.rs) 把三维网格和 [ink.ff](../examples/ink.ff) 的描边放进同一份 GPU 命令中。中间图像始终保留在设备上。使用 `cargo run --release --example scene_filter` 可以复现下图。

![静物的线稿后处理](studio-ink.png)

```rust
let scene = gpu.prepare_scene(&model)?;
let ink = gpu.prepare_render_textures(&effect, &[scene.color()])?;
let mut encoder = gpu.device().create_command_encoder(&Default::default());
scene.encode(&mut encoder);
ink.encode(&mut encoder);
gpu.queue().submit([encoder.finish()]);
```

同一设备上的滤镜可以继续读取 `ink.color()`。只需要最后一帧时使用 `ink.read()?`。`prepare_render_textures` 要求可采样的单层、单采样 RGBA8 UNORM 纹理，按纹理尺寸静态特化，不提前绘制或读回。外部纹理由上游更新，不能通过此会话的 `upload` 覆盖。

### C 和 C++

[头文件](../include/ffgpu.h) 的 `FFScene` 对应一个场景会话。[完整示例](../examples/scene.cpp) 用 RAII 释放资源。在 macOS 运行以下命令。

```sh
cargo build --release --locked
clang++ -std=c++17 -Iinclude examples/scene.cpp -Ltarget/release -lffgpu -Wl,-rpath,@loader_path/release -o target/scene-example
target/scene-example examples/studio.ff out/scene.png metal
```

`ffgpu_scene_load` 接受场景文件或模型，`ffgpu_scene_create` 接受内存源码和资源目录。在创建线程上调用 `ffgpu_scene_set_time`、`ffgpu_scene_set_camera`。用 `ffgpu_scene_render` 获取 `width*height*4` 个 RGBA 字节和可选的 `width*height` 个深度浮点数。`ffgpu_scene_render_png` 保存到文件。最后调用 `ffgpu_scene_free`。创建失败返回空指针，其他返回整数的函数失败返回 -1，之后立即读取 `ffgpu_error()`。设备名可选 `auto`、`cpu`、`gpu`、`metal`、`vulkan`、`d3d`、`opengl`，实际可用后端取决于平台。

Windows x64 包含 `ffgpu.dll`、`ffgpu.lib` 和 `libffgpu.dll.a`。在 Visual Studio x64 开发者终端可以运行 `cl /std:c++17 /EHsc /Iinclude examples\scene.cpp target\release\ffgpu.lib /Fe:target\release\scene-example.exe`。程序和 DLL 放在同一目录。`scripts\check-d3d12.cmd` 是面向 Windows 包的设备测试入口，执行范围见[验证记录](validation.zh.md)。

### WebGPU

先用上面的 `compile` 命令生成 `out/wave-web`。下面在浏览器模块中加载同源目录，模块路径从项目根目录计算。`canvas` 由调用方提供。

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

`draw()` 默认写入 `scene.color` 和 `scene.depth`。`encode(encoder, dest)` 允许追加到自己的命令序列。`setCamera(eye,target)` 会更新视图和透明排序。`await scene.run()` 重新绘制并返回 `{width,height,color,depth}`，其中 `color` 为 Uint8Array，`depth` 为 Float32Array。等待前一次读回结束再发起下一次。释放前调用 `scene.destroy()`。第三个参数可传 `readBytes(URL)` 自定义资源读取，第四个参数支持 `{tune:"auto", samples:7}`。只加载可信的渲染包。

WebGPU 的 [2D 接口](../runtime/render.mjs) 也能直接读取三维颜色纹理。用 `target/release/ffgpu compile examples/ink.ff --size 1280x720 -t webgpu -o out/ink-web` 生成与上面 `wave-web` 同尺寸的滤镜，然后将以下代码放入同一模块。

```js
import {loadPicture} from "./runtime/render.mjs";
const ink = await loadPicture(device, "./out/ink-web/manifest.json");
ink.draw({image: scene.draw()}, context.getCurrentTexture());
```

## 自动选优与实测

编译器进行常量折叠、公共子表达式复用和无用表达式删除。未读取 `shaded` 的片元可以省去内置光照，未使用的 PBR 贴图通道可以略去。相同程序和材质特征共享着色器，网格和贴图可以复用。GPU 会话保留已经上传的几何、纹理和管线。

| 原生选项 | 行为 |
|---|---|
| `--tune baseline` | 通用方案。遍历灯光，纹理坐标取模环绕 |
| `--tune off` | 静态特化。按当前灯光数量和类型展开，利用双线性取样最多只越过一个边界的特点简化寻址 |
| `--tune auto` | 默认。读本地缓存，未命中时在合适的场景实测。像素数低于 65,536 或高于 8,388,608，或按绘制累计的网格与贴图大于 128 MiB 时，优先静态方案 |
| `--tune refresh` | 忽略旧结果，重新对照和测量。两种程序相同时只准备一次 |
| `--verify` | 额外用独立 CPU 光栅器检查当前帧的颜色和深度 |
| `--bench 21 --json` | 默认触发重新选优，每个候选测量 21 轮，再单独复测入选方案。可取 3 到 101 轮。使用 `--verify` 可额外要求 CPU 对照 |

计时前对照候选帧，颜色任一通道偏差超过 3/255 或深度偏差超过 0.00002 就拒绝该候选。预热 3 轮，交替测量，选择有效候选中绘制耗时中位数较小的一个，默认采样 7 轮。`.ffgpu/scene-*.json` 只保存方案名。缓存键包括设备、编译器版本、程序、分辨率、网格数量信息、纹理尺寸、绘制参数和相机，不含时间或全部纹理与顶点内容。时间变化可复用缓存。新建会话时改变相机会重新匹配，已有会话中移动相机无需重新编译。可用 `--cache` 指定目录，`--no-cache` 禁用读写。

WebGPU 的 `loadScene` 仅对带有不同 `generic` 代码的包实测，`auto` 默认在不超过 8,388,608 像素时执行。用队列同步时间比较，结果在 `scene.report`，只保留在该会话中。离线的 `compile` 不运行设备调优。

以下为 `--aa 1` 的历史基准。表中是 Apple M4 Pro 上 [studio.ff](../examples/studio.ff) 在 1280×768 下的绘制中位数。每项采样 21 轮，单位为微秒。前三列时间均不含加载、编译、CPU 校验、读回和保存 PNG。OpenGL 的墙钟时间包含提交及等待，Metal 和 Vulkan 用 GPU 时间戳，不能按此表直接给 API 排名。

| 后端 | 通用方案 | 特化方案 | 入选方案单独复测 | 计时来源 |
|---|---:|---:|---:|---|
| Metal | 193.46 | 165.92 | 151.88 | GPU 时间戳 |
| Vulkan 经 MoltenVK | 204.88 | 175.75 | 181.38 | GPU 时间戳 |
| OpenGL 4.1 | 484.13 | 431.29 | 319.08 | 墙钟同步 |

[完整数据](scene-m4-pro.json) 包含球体、多贴图 glTF、自定义着色器和静物在三种 API 上的 12 次对比，以及早期单采样静物图单独的 31 轮测量。本轮 Metal 的 `tiles` 和 OpenGL 的 `ball` 选择了通用方案，其余选择特化方案。设备负载、频率和驱动缓存会使独立复测与选优结果不同。选优范围限于已实现的等价候选，不承诺任意场景都能得到全局最快结果。

```sh
target/release/ffgpu run examples/studio.ff --device metal --size 1280x768 --aa 1 --verify --bench 21 --json --no-cache -o out/bench.png
node scripts/scene_benchmark.mjs metal vulkan opengl
```

脚本接受当前系统可用的原生后端列表，不传时自动选择 GPU。macOS arm64 二进制包可以直接执行 `scripts/ffgpu-vulkan scene examples/studio.ff --verify -o out/studio-vk.png`。该入口对当前子进程设置本地加载器和驱动路径，自动选择 Vulkan。源码构建需启用 `--features moltenvk`，并配置 Vulkan Loader 和 MoltenVK。在 Windows 可用 `node scripts/scene_benchmark.mjs d3d`。结果写入 `out/scene-benchmark.json`。[测试与复现](validation.zh.md) 给出了各后端实际验证范围。
