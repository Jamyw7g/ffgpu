# FFGPU 0.3.2 语言手册

[English](language.md) · **简体中文** · [文档目录](README.zh.md) · [后端兼容性](compatibility.zh.md)

FFGPU 用 `.ff` 文本文件描述张量计算、逐像素绘图和三维场景。先在文件里写下计算或绘制规则，再决定由谁管理设备。使用 [`Runtime` 直接调用](integration.zh.md)可以得到数组、颜色和深度。用[纯编译器](native-code.zh.md)可以生成五种后端的着色器、资源和原生调用代码。两种方式读同一份源码。

[入门](#第一个程序) · [共用语法](#共用语法) · [张量](#张量算子) · [图片](#2d-图片) · [场景](#3d-场景) · [排错](#常见错误) · [后端兼容性](compatibility.zh.md)

## 第一个程序

[`examples/affine.ff`](../examples/affine.ff) 要求宿主传入名为 `x` 的 5 个数。每个数先乘 2、加 1，然后通过 `relu` 把负数变成 0。最后一行就是结果。

```ff
x = input(5)
relu(x * 2 + 1)
```

从项目或二进制包的根目录运行。源码版先执行 `cargo build --release --locked`。Windows 使用 `target\release\ffgpu.exe`，PowerShell 中把 `@examples/affine.json` 放在单引号内。

```sh
target/release/ffgpu check examples/affine.ff --json
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

`check` 检查类型与形状。`run` 读取 `{"x":[-3,-1,0,2,5]}`，结果形状是 `[5]`，值为 `[0,0,1,5,11]`。`compile` 只需要输入形状，输出 `manifest.json`、目标着色器、四套 C++17 头文件和一个 WebGPU 模块。以后只换这五个数，无需重新编译。改变输入形状时需要重新编译。

### 三种程序怎样区分

| 类型 | 一行示例 | 结果 |
|---|---|---|
| `compute` | `relu([-1,0,2])` | 形状 `[3]` 和数值 `[0,0,2]` |
| `render` | `rgb(u,v,.35)` | 每个输出像素一个 RGBA8 颜色 |
| `scene` | `draw(sphere(),rgb8(255,114,47))` | RGBA8 颜色和每像素一个 `f32` 深度 |

[前端](../src/program.rs)按以下顺序判断。`--kind compute`、`--kind render` 或 `--kind scene` 可显式选择解析方式。

1. 含有 `draw(...)` 的程序按场景解析。原生文件加载器也能把 OBJ、glTF 或 GLB 文件直接作为场景打开。
2. 指定张量形状，或源码含 `input(...)`、`@` 或数组字面量时，按算子解析。`image = input(3,3)` 因此可以是矩阵。
3. 使用未绑定的像素变量、图形函数、画布尺寸或抗锯齿选项时，按图片解析。其他表达式默认为算子。

例如，`0.5` 可以表示标量或一张纯灰图片。单独写 `x` 会读像素横坐标。将 `x` 声明为 `input` 或向宿主传入同名张量，就能让它表示数组。

```sh
target/release/ffgpu eval '0.5' --device cpu
target/release/ffgpu eval '0.5' --kind render --size 256x128 --device cpu -o out/gray.png
target/release/ffgpu eval 'relu(x)' --data '{"x":[-1,2]}' --device cpu
```

## 共用语法

- 文件使用 UTF-8。`#` 开始行尾注释。顶层用换行或分号分隔语句，圆括号和方括号内可以换行。
- 名称区分大小写，以字母或下划线开头，后接字母、数字或下划线。支持 Unicode 字母。先定义再引用，每个名字只能绑定一次。需要中间结果时定义新名字。
- 数值写成 `3`、`.25`、`-1.5` 或 `2e-3`。可见数值使用有限的 32 位浮点数。尺寸、数组形状和部分函数参数有额外的整数或常量约束。
- 算子和图片返回最后一条语句的值，最后一条赋值也产生输出。场景由一条或多条 `draw` 提交绘制。没有 `return`、可变赋值、用户定义函数、通用循环或任意内存写入。
- 算子和图片函数按位置传参。场景命令、模型和材质构造函数可以用具名参数，位置参数必须在前。场景资源路径使用双引号，如 `model("models/vase.glb")`，相对于源文件解析。

### 运算优先级

| 从高到低 | 写法 | 说明 |
|---|---|---|
| 1 | `(x)`、`f(x)`、`p.xyz` | 分组、调用、场景向量分量访问 |
| 2 | `-x` | 一元取负 |
| 3 | `* / @` | 乘、除、二维矩阵乘法。`@` 仅用于算子 |
| 4 | `+ -` | 加、减 |
| 5 | `< <= > >= == !=` | 逐元素或逐分量比较，真为 1，假为 0 |

同级二元运算从左到右结合。比较不能连写。用 `(x > 0) * (x < 1)` 表示两个条件同时成立。`where(condition,a,b)` 在条件非零时选 `a`，否则选 `b`。**两个分支都可能求值**，因此要让除数、开方和对数在两边都有定义。

### 同名表达式的差异

| 表达式 | 算子 | 图片 | 场景 |
|---|---|---|---|
| `[1,2,3]` | 一维张量 | 用 `rgb` 构造颜色 | 三维向量 |
| `x`、`u` | 宿主输入或变量 | 像素横坐标和归一化横坐标 | 局部位置和纹理坐标的第一分量 |
| `rgb(r,g,b)` | 不适用 | 四通道颜色，透明度为 1 | 三分量向量 |
| `shift(a,dy,dx)` | 移动二维索引，偏移是整数字面量 | 在邻近像素重新计算表达式，偏移是整数常量 | 不适用 |
| `sample` | 不适用 | `sample(image,u,v)`，取原图，边缘钳制 | `sample(uv)`，片元读取重复寻址的基础色贴图 |
| `length` | 不适用 | `length(dx,dy)` | `length(vector)` |
| `max` | `max(a)` 全局归约，`max(a,b)` 逐元素 | 两参数逐分量 | 两参数逐分量 |

## 张量算子

### 数据与形状

所有张量按行优先连续排列。标量的形状为 `[]`，仍包含一个值。`input()` 声明标量，`input(4)` 声明长度为 4 的向量，`input(2,3)` 声明两行三列的矩阵。维度必须是正整数字面量。每个张量最多 6 维、33,554,432 个 `f32` 元素，即 128 MiB。

- 数组字面量由非空、等长的嵌套数字列表组成，允许尾随逗号。用 `[[1,2],[3,4]]` 表示 2×2 矩阵。大数组优先从宿主传入。
- `input` 必须单独赋值。声明的名称与形状应和 JSON 或宿主输入一致。省略声明时，编译器需要从 `--data`、`Compiler.shapes` 或运行时参数获取形状。原生和浏览器的直接调用可以推断未声明的一维缓冲长度。
- 广播从最右侧对齐。对应维度相等或其中一边为 1 时可以组合，缺少的前导维度当作 1。`[8,1,64]` 和 `[3,64]` 可以广播为 `[8,3,64]`。编译器通过索引访问原数据。

```ff
a = [[1], [2], [3]]
b = [10, 20]
a * b
```

[广播示例](../examples/guide/broadcast.ff)将 `[3,1]` 和 `[2]` 广播为 `[3,2]`，结果按行依次为 `[10,20,20,40,30,60]`。

### 算子速查

| 写法 | 运算 | 输出形状 |
|---|---|---|
| `x+y`、`x-y`、`x*y`、`x/y` | 对应元素加、减、乘、除 | 广播形状 |
| `a @ b` | 矩阵乘法，输入必须为 `[M,K]` 和 `[K,N]` | `[M,N]` |
| `abs sqrt exp log sin cos tanh floor ceil relu sigmoid` | 各接受一个参数。`log` 为自然对数，三角函数用弧度 | 输入形状 |
| `min(x,y)`、`max(x,y)`、`clamp(x,lo,hi)` | 逐元素最小值、最大值、限幅。限幅等价于 `min(max(x,lo),hi)` | 广播形状 |
| `x > y` 等比较、`where(c,x,y)` | 产生 0 或 1 的掩码，用掩码选择元素 | 广播形状 |
| `sum(x)`、`mean(x)`、`max(x)` | 全局求和、平均值、最大值 | 标量 `[]` |
| `rowsum(x)`、`rowmean(x)`、`rowmax(x)` | 沿最后一维归约。至少需要一维 | 保留维数，最后一维变成 1 |
| `softmax(x)` | 最后一维先减行最大值，再指数化并归一化。至少需要一维 | 输入形状 |
| `transpose(x)` | 二维矩阵交换行列 | `[M,N] → [N,M]` |
| `reshape(x,m,n,...)` | 保持元素个数和行优先顺序 | 指定形状 |
| `arange(n)` | 生成从 0 到 `n-1` 的浮点序列 | `[n]` |
| `shift(x,dy,dx)` | 二维输出 `(r,c)` 读取 `(r+dy,c+dx)`，超界时取最近边界 | 输入矩阵形状 |

下面的 [`predict.ff`](../examples/predict.ff) 先做矩阵乘法，再给每一行加上同一份偏置，最后得到两行概率。

```ff
x = [[1, 2, 3], [-1, 1, 0]]
w = [[1, 0], [0, 1], [1, -1]]
b = [1, 2]
softmax(relu(x @ w + b))
```

`x @ w` 的形状为 `[2,2]`。加偏置并激活后得到 `[[5,1],[0,3]]`，最终约为 `[[.982014,.017986],[.047426,.952574]]`。更多示例见[行归一化](../examples/normalize.ff)、[边缘检测](../examples/edges.ff)和[注意力](../examples/attention.ff)。

### 算子语法简表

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

`separator` 表示顶层换行或分号。括号内不能写多条语句。`input`、`arange`、`reshape` 的尺寸以及 `shift` 的偏移还受上表的参数规则约束。

## 2D 图片

图片程序对每个像素执行一遍表达式。`x,y` 以像素为单位，左上角像素中心为 `(.5,.5)`。`u=x/width` 向右增大，`v=y/height` 向下增大。写一个标量会得到不透明灰度图，写颜色会得到直通透明度的 RGBA8 图。

```ff
sky = mix(rgb8(26,42,92), rgb8(255,157,119), v)
sun = opacity(rgb8(255,238,161), circle(.62,.41,.13))
over(sun, sky)
```

参见 [sky.ff](../examples/guide/sky.ff)。圆心使用归一化坐标，半径是画布高度的 13%。第二条命令把前一张图作为 `image` 做灰度处理。图片程序也可以传给 `compile` 生成全屏顶点和片元着色器。

```sh
target/release/ffgpu run examples/guide/sky.ff --size 960x540 --aa 4 -o out/sky.png
target/release/ffgpu eval 'gray(image)' -i out/sky.png -o out/gray.png
target/release/ffgpu compile examples/guide/sky.ff --size 960x540 --aa 4 -t metal,opengl --cpp sky -o out/sky
```

![二维程序输出的天空渐变与抗锯齿圆形](sky.png)

| 任务 | 可用名称与规则 |
|---|---|
| 构造与拆分 | `rgb`、`rgba` 接收 0 到 1 范围的常用分量，`rgb8`、`rgba8` 除以 255。用 `red`、`green`、`blue`、`alpha` 提取通道 |
| 采样 | `image`、`image2` 对应输入图。`sample(image,1-u,v)` 水平翻转。`shift(image,0,1)` 读取右邻像素 |
| 颜色与合成 | `luma` 返回亮度，`gray` 和 `invert` 保留透明度。`opacity(c,t)` 乘透明度，`over(fg,bg)` 进行前景覆盖 |
| 形状与滤镜 | `circle`、`rect` 生成覆盖率。`blur`、`sharpen`、`edges` 处理邻域。`noise(x,y)` 生成平滑噪声 |
| 数学 | 支持上面的逐元素一元函数、`min`、`max`、`clamp`、`where`，以及 `mix`、`smoothstep`、`length(a,b)`、`fract` |

图片中的标量会广播到四个通道，包括透明度。只想降低亮度时，用 `rgba(red(c)*.5,green(c)*.5,blue(c)*.5,alpha(c))`。输入纹理由宿主提供。执行前可用 `check --json` 查看优化后仍须绑定的 `inputs`。完整函数签名和采样约定见[图片手册](rendering.zh.md)。

## 3D 场景

一行 `draw(sphere())` 会使用默认相机、灯光和深度缓冲。下面给球体加上材质、顶点动画和边缘光，并让球体随时间变形。`time` 由宿主按秒传入。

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

参见 [rim.ff](../examples/guide/rim.ff)。可以在同一尺寸下直接出图或交给原生宿主。

```sh
target/release/ffgpu run examples/guide/rim.ff --time .6 --size 640x360 -o out/rim.png --depth-raw out/rim.f32
target/release/ffgpu compile examples/guide/rim.ff --time .6 --size 640x360 -t all --cpp rim -o out/rim
```

![0.6 秒时顶点位移和边缘光的效果](rim.png)

### 场景命令和资源

| 入口 | 用法 |
|---|---|
| `camera(eye,target,fov,near,far,up,ortho)` | 默认右手空间，Y 轴朝上。`fov` 是垂直视场角，单位为度。`ortho` 为正值时指定正交视野高度 |
| `background(color)`、`ambient(color)`、`depth(enabled)` | 场景级清屏色、环境光、深度测试开关。开关用 `true` 和 `false` |
| `sun(direction,power,color)`、`point(at,power,color)` | 平行光方向从表面指向光源。点光源使用世界坐标。最多 8 个直接光源 |
| `sphere`、`cube`、`plane`、`torus`、`cylinder`、`cone`、`triangle` | 内置网格。`model("file.glb",fit=2)` 支持静态 OBJ、glTF、GLB。`fit=0` 保留原始尺寸 |
| `material(color,metal,rough,texture,emission,unlit,alpha,cutoff,blend,normal_map,orm)` | 参数可省略。用具名参数指定材质贴图和透明度。几何变换与材质参数应是编译期常量 |
| `draw(model,material,at,rotate,scale,vertex,fragment,normal,varying,discard,write_depth)` | 只有模型必填。先缩放、按 X、Y、Z 旋转，再平移。`rotate` 用度数。支持传入颜色替代材质 |

### 顶点与片元

顶层 `vertex`、`fragment` 用于后续绘制，单次 `draw` 的同名参数可以覆盖它们。编译器按表达式最后使用的阶段检查变量。`[x,y,z]`、`[uv,1]`、`vec2`、`vec3`、`vec4` 构造向量，用 `.xy`、`.rgb`、`.a` 提取或重排分量。

| 位置 | 可用值与返回约定 |
|---|---|
| 共用 | `position` 及 `x y z`、`uv` 及 `u v`、`color`、`eye`、`time`、`width`、`height`、`pi`。`normal` 在顶点阶段是局部法线，在片元阶段是世界法线 |
| 顶点 | `vertex` 返回三分量局部位置或四分量齐次裁剪坐标。`project(p)` 仅可用于顶点。`normal=` 接受局部三维法线 |
| 插值 | `draw(...,varying=uv)` 将 1 到 4 个值补零至四分量，通过透视校正插值传给片元。片元可读 `varying.xy` |
| 片元 | 可用 `world view base alpha shaded depth varying` 和 `sample(uv)`。`fragment` 返回灰度、RGB 或 RGBA。前两者沿用材质透明度。采样需要基础色贴图 |
| 可见性 | `discard=` 为非零标量时丢弃片元。`write_depth=` 选择是否写深度。深度越小越近，清除值为 1 |

向量支持逐分量算术与显式向量函数，例如 `dot`、`cross`、`normalize`、`reflect`。更多函数和阶段限制见[场景手册](scene.zh.md)。参考[自定义三角形](../examples/shaders.ff)、[贴图与边缘光](../examples/paint.ff)、[静物场景](../examples/studio.ff)。

## 常见错误

| 现象 | 原因与处理 |
|---|---|
| `Name ... is already defined` | `x = x + 1` 重复绑定。改用 `next_x = x + 1` |
| `Unknown name` | 先声明输入或传入同名数据，检查大小写。离线编译推荐显式写 `x = input(5)` |
| `inner dimensions do not match` | 检查矩阵形状。`[2,3] @ [4,1]` 无效，右侧应为 `[3,N]` |
| 期望图片却得到数值 | 为标量表达式指定 `--kind render` 或 `--size` |
| 取样或插值失败 | 核对所在阶段。片元的 `sample` 需要基础色贴图，读取 `varying` 必须给当前 `draw` 传入 `varying=` |
| 大图分配失败 | 同时检查设备上限、内部采样尺寸、读回缓冲和显存。先降到 `--aa 1` 再定位瓶颈 |

## 编译流程与数值约定

1. [词法和表达式解析](../src/parser.rs)与[场景解析](../src/scene/parser.rs)根据源码创建表达式图。诊断消息会标出相关行列。单份源码上限为 4 MiB。标准算子与图片图最多 8,192 个节点，场景表达式图最多 16,384 个节点，图深上限均为 128。节点数与图像分辨率无关。
2. [张量图](../src/ir.rs)推导形状、复用相同表达式、折叠常量并从输出追踪存活节点。[调度器](../src/plan.rs)划分同步边界和缓冲槽位。每阶段最多有一个矩阵乘法、Softmax 或归约核心，可以融合输入变换或同形状的输出变换。单个阶段最多 7 个只读输入、1 个可写输出，超过绑定或融合限制会切分。
3. [着色器生成](../src/shader.rs)利用已知形状处理矩阵尾块、工作组和边界。线性派发超过 65,535 个工作组时拆成二维网格。全局归约超过 4,096 项时分成每组最多 1,024 项的部分结果，再递归合并。求平均时最后除以原始长度。
4. [后端](../src/backend.rs)通过 Naga 校验 WGSL 并翻译到目标格式。Vulkan 导出区分工作组数组和存储缓冲区的布局，存储缓冲区保留 `ArrayStride`。运行时可在设备上[实测选择候选](performance.zh.md)。静态导出和真实设备上的最快候选可能不同。

输入和中间值应保持有限。避免除零、负数开方、非正数取对数和指数溢出。超过 `2^24` 后，连续整数无法全部精确表示为 `f32`。GPU 可用融合乘加，归约顺序与设备数学函数也会影响末位。CPU 参考用 `f64` 累加矩阵内积、各次求和和 Softmax 的指数和，节点结果转回 `f32`。

算子 `--verify` 对每个阶段逐项检查 `abs(actual - expected) <= 0.0002 + 0.0003 * abs(expected)`，并拒绝非有限值。严重抵消或临界比较可能超出容差。图片和场景使用独立的[颜色与深度判据](validation.zh.md)。

[文档目录](README.zh.md) · [后端兼容性](compatibility.zh.md) · [在应用中调用](integration.zh.md) · [原生代码生成](native-code.zh.md)
