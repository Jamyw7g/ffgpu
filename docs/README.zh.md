# FFGPU 0.3.2 文档

[English](README.md) · **简体中文** · [项目主页](https://jamyw7g.github.io/ffgpu/zh.html) · [在线手册](https://jamyw7g.github.io/ffgpu/docs.html#zh/home) · [语言手册](language.zh.md) · [后端兼容性](compatibility.zh.md)

用 `.ff` 写张量算子、图片处理或 3D 场景。应用可以直接调用运行时拿到结果，也可以在构建时生成着色器和调用代码，交给自己的 GPU 管线执行。

官网、手册和仓库默认显示英文。点击任一页面顶部的语言链接即可切换到简体中文。也可以收藏[中文主页](https://jamyw7g.github.io/ffgpu/zh.html)或[中文手册](https://jamyw7g.github.io/ffgpu/docs.html#zh/home)，下次直接打开中文版。

## 从哪里开始

| 目标 | 入口 | 读完可以做什么 |
|---|---|---|
| 写第一个程序 | [语言手册](language.zh.md) | 掌握语法、类型、形状、内置函数和错误提示 |
| 确认设备和驱动 | [后端兼容性](compatibility.zh.md) | 区分已实测、仅验证编译和有条件支持的组合 |
| 获取数值或像素 | [跨平台直接调用](integration.zh.md) | 在 C、C++、Rust 或浏览器中准备和复用任务 |
| 使用已有 GPU 设备 | [生成原生代码](native-code.zh.md) | 使用四种 C++17 头文件或 WebGPU 模块 |
| 自行加载着色器 | [后端接入细节](backends.zh.md) | 根据清单创建管线、绑定资源、处理同步和绘制 |

## 同一程序，两种用法

从项目或原生二进制包的根目录开始。源码版先执行 `cargo build --release --locked`。纯编译版提供 `check` 和 `compile`。浏览器使用 [WebAssembly SDK](integration.zh.md#webgpu)。

打开 [affine.ff](../examples/affine.ff)。第一行声明输入，第二行给出结果。

```ff
x = input(5)
relu(x * 2 + 1)
```

**直接调用**时，运行时选设备、准备管线并计算。[affine.json](../examples/affine.json) 中的五个数应得到 `[0, 0, 1, 5, 11]`。PowerShell 中用单引号包住 `@examples/affine.json`。

```sh
target/release/ffgpu run examples/affine.ff --data @examples/affine.json
```

**原生编译**时，构建机无需 GPU。`manifest.json` 记录资源布局和入口。应用可以直接用生成的头文件或 `program.mjs`。用 `-t metal` 等选项指定目标，单独导出 WebGPU 时省略 `--cpp affine`。

```sh
target/release/ffgpu compile examples/affine.ff -t all --cpp affine -o out/gen/affine
```

| 平台 | 着色器或二进制 | 调用示例 |
|---|---|---|
| Metal | MSL | [Objective-C++](native-code.zh.md#metal) |
| OpenGL | GLSL | [C++](native-code.zh.md#opengl) |
| Vulkan | SPIR-V | [C++](native-code.zh.md#vulkan) |
| D3D12 | HLSL，DXC 可生成 DXIL | [C++](native-code.zh.md#d3d12) |
| WebGPU | WGSL | [JavaScript](native-code.zh.md#webgpu) |

## 按任务深入

- **张量算子** · [形状与算子速查](language.zh.md#张量算子) · [矩阵乘法](../examples/linear.ff) · [注意力](../examples/attention.ff) · [预测](../examples/predict.ff)
- **图片渲染** · [坐标、颜色和采样](rendering.zh.md) · [渐变](../examples/gradient.ff) · [玻璃球](../examples/lens.ff) · [图层](../examples/layers.ff)
- **3D 渲染** · [模型、材质与光照](scene.zh.md) · [顶点和片元](scene.zh.md#自定义顶点与片元) · [深度](../examples/depth.ff) · [抗锯齿](scene.zh.md#尺寸与抗锯齿)
- **性能** · [自动调优与缓存](performance.zh.md) · [与手写 Metal 的对照](backends.zh.md#metal-内核性能实测)
- **验证** · [示例集结果](compatibility.zh.md#示例集实测与复现) · [测试与复现](validation.zh.md) · [项目概览](../README.zh.md)

从源码目录运行以下命令，检查两种语言的代码块、站内链接和每一段完整 `.ff` 示例的五目标编译。

```sh
python3 tests/documentation.py --cli target/release/ffgpu
```

加 `--device cpu` 可运行代码片段。使用完整运行库时，可加 `--device metal`、`--device vulkan`、`--device opengl` 或 `--device d3d`，在指定设备上对照 CPU。macOS 的 OpenGL 会单独列出跳过的算子。

## 语言设置

官网、手册和命令行默认使用英文。首次构建后，在项目根目录运行下面的命令。`--lang zh` 只影响当前命令的帮助和摘要。`--lang en` 显式选择英文，标准版和纯编译器版都支持这两个选项。

```sh
target/release/ffgpu --help
target/release/ffgpu --lang zh --help
target/release/ffgpu compile --lang zh --help
target/release/ffgpu --lang zh check examples/affine.ff
```

`.ff` 语法、命令名、参数、JSON 字段和生成的原生代码保持一致。编译器和驱动的原始诊断保留英文，便于搜索错误信息。`ffgpu --lang zh view` 生成的 3D 预览默认以中文打开。图片和 3D 预览页均可在顶部切换语言，也可以在网址末尾加 `#zh` 或 `#en`。

仓库中不带语言后缀的 Markdown 文件是英文版，`.zh.md` 是配套的简体中文版。两版共用示例，运行 `python3 tests/documentation.py` 可以检查代码块、小节顺序和链接。

## 离线阅读

打开文档包内的 `index.html` 即可离线查阅两种语言的全部章节、图例和示例源码。按 `/` 搜索，切换语言时保留当前小节。外部规范链接需要网络。运行示例请使用源码包或相应平台的运行包。

从完整源码仓库生成文档只需要 Python 3 和 Cargo，首次构建时 Cargo 会获取单独锁定的 Markdown 渲染依赖。默认入口 `out/ffgpu-0.3.2-docs.html` 使用英文，`out/ffgpu-0.3.2-docs.zh.html` 直接打开简体中文。两个入口都能切换语言，原有 `.en.html` 英文入口也可以继续使用。`out/ffgpu-0.3.2-docs.zip` 包含双语阅读器和原始 Markdown 文件。

```sh
python3 scripts/build-docs
```

## 项目主页与发布检查

[在线试写](https://jamyw7g.github.io/ffgpu/zh.html#playground)在浏览器内编译，支持五种目标。选择算子、2D 图片或 3D 场景后可以修改源码。点击运行会使用本机 WebGPU，点击编译会生成所选平台的代码。下载的 ZIP 包含清单、着色器和调用文件。在当前标签页切换语言时，草稿、选中的示例、后端和编译结果都会保留。代码只保存在本页内存中，刷新前请先复制要保留的修改。

从源码构建主页需要 Python 3、Rust、WebAssembly 目标和 Rust 随附的许可文件。测试下载包还需要 Node.js 18 或更高版本。以下命令用同一份源码生成两个语言版本、在线手册和浏览器编译器。

```sh
rustup target add wasm32-unknown-unknown
python3 scripts/build-site
python3 tests/site.py
python3 -m http.server 8000 --bind 127.0.0.1 --directory out/site
```

在浏览器里打开 [本地主页](http://127.0.0.1:8000/)。GitHub Pages 从 `gh-pages` 分支根目录发布，只需把 `out/site/` 的内容放入这个分支，保留空文件 `.nojekyll`。源代码和构建脚本保留在 `main`。更新源码后需要重新构建和发布主页。

分发 Rust 编译产物时，用 `python3 scripts/cargo-public build --locked --release` 重新映射本机路径。网站构建会自动扫描输出。提交前可检查 Git 暂存区，也可直接检查目录和 ZIP。扫描覆盖常见凭据、本机标识、路径和 PNG 元数据，仍需人工复核发布范围及提交邮箱。

```sh
python3 scripts/check-privacy --staged
python3 scripts/check-privacy out/site
python3 tests/privacy.py
```
