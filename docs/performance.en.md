# Automatic tuning and performance

[Chinese](performance.md) · **English** · [Contents](README.en.md) · [Language reference](language.en.md) · [Backend compatibility](compatibility.en.md)

The [0.3.1 Metal kernel comparison](backends.en.md#metal-kernel-measurements) alternates the default export, a device-tuned plan and two handwritten implementations in one host.

For 3D see [scene tuning and timing](scene.en.md#automatic-tuning-and-measurements). For images see [draw candidates, pixel checks and performance](rendering.en.md#automatic-tuning-and-timing). This page covers tensor tuning. The matrix and reduction results below are historical measurements from version 0.1.

## Selection rules

| Option | Behavior |
|---|---|
| `--tune baseline` | One value per thread for elementwise operations, one output per thread for matrix multiplication and a 128-thread tree for reductions |
| `--tune off` | Use the preferred plan for the shape. Compile-time fusion and constant simplification still apply |
| `--tune auto` | Read the cache first. On a miss, tune the graph if any stage reaches 65,536 output elements, reduction input elements or matrix multiply-adds. Smaller graphs use a static plan |
| `--tune refresh` | Repeat the search for any size. `bench` defaults to this mode with CPU checks enabled |

`--tune auto` is the default for `run` and `eval`. Offline `build` selects a static plan without estimating the deployment device's performance.

The search includes scalar and four-wide elementwise kernels with 64, 128 or 256 threads, direct matrix multiplication, shared-memory tiles, register tiles, vector loads and four-way unrolling along K. Row reductions can be serial or use 32, 64, 128 or 256 threads in a tree. Softmax also tries keeping short rows in registers. The tuner skips candidates incompatible with the shape.

1. Compile candidates and run them with real inputs. `--verify` compares each stage against CPU. Otherwise the reference is the first runnable GPU candidate with finite results, preferring the baseline. Failing candidates appear in `rejected`. If none pass, the tuner returns an error.
2. Warm up and automatically choose up to 64 repetitions per batch. Native execution prefers GPU timestamps and falls back to timing from submission through queue synchronization. Rotate the starting candidate each round and select by median time per stage.
3. Compare the stage winners together against the baseline and static graphs on the same device and inputs. Measure identical plans once. The whole-graph check can select a verified baseline or static combination.
4. Atomically write schedule names to `.ffgpu/`. The cache key includes adapter data, backend, visible driver information, device limits, version and WGSL for every candidate. Shapes and operators are encoded in the shaders. Cached data excludes user tensors, executables and native pipelines. Use `refresh` after driver updates.

The tuner seeks the best measured plan for this device, input and candidate set. It cannot exhaust all schedule combinations or control temperature, other processes and future inputs. Cache hits skip ongoing performance measurement.

## M4 Pro measurements

Measurements used an Apple M4 Pro on macOS 27.3.1 with Metal, a release build, f32, 11 timing rounds and CPU verification. All table times are in microseconds. The [full JSON](metal-m4-pro.json) contains candidates per stage, maximum absolute errors, batch sizes, timing ranges, whole-graph comparisons and separate-process results.

### Alternating whole graphs in one session

Times are medians from `search.comparison.trials`. The baseline also uses operator fusion. Ratios divide baseline time by selected time. The comparison covers FFGPU schedules only and makes no claim about vendor libraries, other languages or peak throughput.

| Example | Dispatches | Baseline | Static | Selected | Baseline / selected |
|---|---:|---:|---:|---:|---:|
| linear, 256×512 by 512×256, bias and ReLU | 1 | 238.74 | 30.15 | 30.15 | 7.92× |
| gemm, 512×512 square matrices | 1 | 869.12 | 82.27 | 82.27 | 10.56× |
| map, 4,194,304 elements | 1 | 209.59 | 210.08 | 205.94 | 1.02× |
| softmax，2048×513 | 1 | 40.46 | 40.01 | 33.97 | 1.19× |
| dot, 1,048,579 elements | 2 | 24.16 | 24.16 | 23.54 | 1.03× |
| normalize，2048×513 | 4 | 72.77 | 72.77 | 66.58 | 1.09× |
| attention, 128×64 single head | 3 | 34.90 | 17.34 | 16.99 | 2.05× |
| edges，1080×1920 | 1 | 52.00 | 52.00 | 36.91 | 1.41× |

`linear` selected `packed-8x2` and `gemm` selected `packed-8x8`, matching static selection. Vectorization and register reuse account for most of these gains. Using the selection samples in the table introduces selection bias. Small differences can fall within noise.

### Rerunning in separate processes

Use the same shapes and a fixed seed and rotate the order across rounds. Start three fresh processes per mode, take each process's median over 11 rounds, then take the median of those three medians. Only prepared whole-graph dispatches count. The script checks cache hits.

| Example | Baseline | Static | Auto with cache |
|---|---:|---:|---:|
| linear | 229.28 | 29.99 | 30.10 |
| gemm | 948.75 | 82.37 | 84.36 |
| map | 267.99 | 247.51 | 265.21 |
| softmax | 65.00 | 100.08 | 105.29 |
| dot | 26.72 | 26.03 | 24.83 |
| normalize | 102.46 | 100.21 | 88.11 |
| attention | 36.32 | 19.42 | 17.00 |
| edges | 142.64 | 143.81 | 126.77 |

Separate processes expose changes in the execution environment. The cached softmax plan had process medians of about 130.80, 105.29 and 43.92 µs. Its aggregate was slower than baseline in this run. Cached map was also slower than static. Remeasure both on the deployment device under the expected workload.

Before whole-graph comparison was added, the first independent run reported 211.58 and 238.09 µs for baseline and auto map, both using `map-128x1`. Dot measured 25.27 and 31.27 µs respectively. Identical code can vary across processes. Same-session comparisons are now primary, with separate runs retained as an additional check.

## Startup cost and reproduction

In `bench --json`, `prepare_ms` covers pipeline preparation, input uploads, CPU checks and candidate search. Opening the device is separate. `run_readback_ms` covers one whole-graph run and host readback. `graph.median_us` measures repeated runs with data on the GPU. In this run `gemm` took about 613 ms to prepare with full tuning and 0.353 ms for one run with readback. Prefer static plans for small one-off tasks and keep sessions for frequent calls.

```sh
cargo build --release --locked
target/release/ffgpu bench examples/gemm.ff --device metal --samples 11 --json
python3 scripts/benchmark.py --device metal --out out/benchmark.json
```

On other devices replace `metal` with `gpu` or the corresponding native backend. The script keeps its tuning cache in a temporary directory and preserves the measurements checked into the project.
