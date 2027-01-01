# FFGPU 0.3.2 文档

**简体中文** · [English](README.en.md) · [项目主页](https://jamyw7g.github.io/ffgpu/) · [在线手册](https://jamyw7g.github.io/ffgpu/docs.html#zh/home) · [语言手册](language.md) · [后端兼容性](compatibility.md)

用 `.ff` 写张量算子、图片处理或 3D 场景。应用可以直接调用运行时拿到结果，也可以在构建时生成着色器和调用代码，交给自己的 GPU 管线执行。

## 从哪里开始

| 目标 | 入口 | 读完可以做什么 |
|---|---|---|
| 写第一个程序 | [语言手册](language.md) | 掌握语法、类型、形状、内置函数和错误提示 |
| 确认设备和驱动 | [后端兼容性](compatibility.md) | 区分已实测、仅验证编译和有条件支持的组合 |
| 获取数值或像素 | [跨平台直接调用](integration.md) | 在 C、C++、Rust 或浏览器中准备和复用任务 |
| 使用已有 GPU 设备 | [生成原生代码](native-code.md) | 使用四种 C++17 头文件或 WebGPU 模块 |
| 自行加载着色器 | [后端接入细节](backends.md) | 根据清单创建管线、绑定资源、处理同步和绘制 |

## 同一程序，两种用法

从项目或原生二进制包的根目录开始。源码版先执行 `cargo build --release --locked`。纯编译版提供 `check` 和 `compile`。浏览器使用 [WebAssembly SDK](integration.md#webgpu)。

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
| Metal | MSL | [Objective-C++](native-code.md#metal) |
| OpenGL | GLSL | [C++](native-code.md#opengl) |
| Vulkan | SPIR-V | [C++](native-code.md#vulkan) |
| D3D12 | HLSL，DXC 可生成 DXIL | [C++](native-code.md#d3d12) |
| WebGPU | WGSL | [JavaScript](native-code.md#webgpu) |

## 按任务深入

- **张量算子** · [形状与算子速查](language.md#张量算子) · [矩阵乘法](../examples/linear.ff) · [注意力](../examples/attention.ff) · [预测](../examples/predict.ff)
- **图片渲染** · [坐标、颜色和采样](rendering.md) · [渐变](../examples/gradient.ff) · [玻璃球](../examples/lens.ff) · [图层](../examples/layers.ff)
- **3D 渲染** · [模型、材质与光照](scene.md) · [顶点和片元](scene.md#自定义顶点与片元) · [深度](../examples/depth.ff) · [抗锯齿](scene.md#尺寸与抗锯齿)
- **性能** · [自动调优与缓存](performance.md) · [与手写 Metal 的对照](backends.md#metal-内核性能实测)
- **验证** · [示例集结果](compatibility.md#示例集实测与复现) · [测试与复现](validation.md) · [项目概览](../README.md)

从源码目录运行以下命令，检查两种语言的代码块、站内链接和每一段完整 `.ff` 示例的五目标编译。

```sh
python3 tests/documentation.py --cli target/release/ffgpu
```

加 `--device cpu` 可运行代码片段。使用完整运行库时，可加 `--device metal`、`--device vulkan`、`--device opengl` 或 `--device d3d`，在指定设备上对照 CPU。macOS 的 OpenGL 会单独列出跳过的算子。

## 离线阅读

打开文档包内的 `index.html` 即可离线查阅两种语言的全部章节、图例和示例源码。按 `/` 搜索，切换语言时保留当前小节。外部规范链接需要网络。运行示例请使用源码包或相应平台的运行包。

从完整源码仓库生成文档只需要 Python 3 和 Cargo，首次构建时 Cargo 会获取单独锁定的 Markdown 渲染依赖。中文和英文入口分别是 `out/ffgpu-0.3.2-docs.html` 和 `out/ffgpu-0.3.2-docs.en.html`，两者都可以切换语言。`out/ffgpu-0.3.2-docs.zip` 包含双语阅读器和原始 Markdown 文件。

```sh
python3 scripts/build-docs
```

## 项目主页与发布检查

[在线试写](https://jamyw7g.github.io/ffgpu/#playground)在浏览器内编译，支持五种目标。选择算子、2D 图片或 3D 场景后可以修改源码。点击运行会使用本机 WebGPU，点击编译会生成所选平台的代码。下载的 ZIP 包含清单、着色器和调用文件。页面不会把编辑器里的代码上传到服务器。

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
