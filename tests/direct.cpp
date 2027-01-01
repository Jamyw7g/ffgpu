// Keep assertions active in optimized test binaries.
#ifdef NDEBUG
#undef NDEBUG
#endif
// Compile this file once per host. Pass a device name to select an adapter.
#include "ffgpu.hpp"
#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstring>
#include <iostream>
#include <limits>

template <class F> void fails(F &&call) {
    try {
        call();
    } catch (const std::exception &e) {
        assert(*e.what());
        return;
    }
    throw std::logic_error("Expected a failure");
}

static void check_compiler() {
    using namespace ffgpu;
    FFSource invalid{};
    assert(!ffgpu_compile(nullptr) && *ffgpu_error());
    assert(!ffgpu_compile(&invalid));
    invalid.file = "examples/ball.ff";
    invalid.source = ".5";
    assert(!ffgpu_compile(&invalid));
    assert(!ffgpu_emit(nullptr, "metal", 0));
    FFFile file{};
    assert(!ffgpu_package_count(nullptr));
    assert(ffgpu_package_file(nullptr, 0, &file) == -1);
    fails([] { Program::compile("draw()"); });
    fails([] { Program::compile("0.5", {0, 1}); });
    auto pack = Program::load("examples/affine.ff").emit("metal,vulkan");
    assert(pack.size() == 3);
    assert(pack.text("manifest.json").find("compute") != std::string_view::npos);
    assert(pack.text("kernel_000.metal").find("kernel") != std::string_view::npos);
    auto spv = pack.file("kernel_000.spv");
    assert(spv.size > 4 && spv.data[0] == 3 && spv.data[1] == 2 && spv.data[2] == 35 && spv.data[3] == 7);
    fails([&] { (void)pack[pack.size()]; });
    fails([&] { (void)pack.file("absent"); });
    fails([] { (void)Program::compile("1").emit("invalid"); });
    auto scene = Program::load("examples/ball.ff", {127, 73, 4}).emit("all");
    assert(scene.file("resolve.frag.metal").size > 0);
    assert(scene.file("resolve.frag.spv").size > 0);
    assert(scene.file("resolve.frag").size > 0);
    assert(scene.file("resolve.frag.hlsl").size > 0);
    assert(scene.file("resolve.frag.wgsl").size > 0);
    assert(scene.file("program.mjs").size > 0);
    assert(pack.size() == 3);
    auto module = Program::load("examples/affine.ff");
    auto code = module.emit_cpp("affine", "opengl,metal");
    assert(code.text("affine.metal.hpp").find("dispatchThreadgroups") != std::string_view::npos);
    assert(code.text("affine.opengl.hpp").find("glDispatchCompute") != std::string_view::npos);
    fails([&] { (void)module.emit_cpp("../invalid"); });
}

#ifndef FFGPU_COMPILER_ONLY
static void check_native(const char *device) {
    using namespace ffgpu;
    assert(!ffgpu_runtime_create("bad"));
    FFOutput empty{};
    assert(!ffgpu_job_run(nullptr, &empty));
    assert(!ffgpu_prepare(nullptr, nullptr, nullptr, 0, nullptr, 0));
    assert(ffgpu_job_upload(nullptr, nullptr, 0) == -1);
    assert(ffgpu_job_set_camera(nullptr, nullptr, nullptr) == -1);
    assert(ffgpu_job_set_time(nullptr, 0) == -1);
    assert(ffgpu_job_filter(nullptr, "gray(image)") == -1);
    assert(ffgpu_job_then(nullptr, nullptr) == -1);
    Runtime gpu(device);
    std::cout << gpu.device() << '\n';
    auto picture = gpu.eval("rgb(u,v,0)", {53, 31});
    assert(picture->width == 53 && picture->height == 31);
    if (std::strcmp(device, "opengl")) {
        auto vector = gpu.eval("relu(x*2+1)", {}, {{"x", {-1, 2, -3, 4}}});
        assert(vector->count == 4 && vector->values[3] == 9);
        auto matrix = Program::compile("x=input(2,2); x @ x");
        auto result = gpu.run(matrix, {{"x", {2, 2}, {-1, 2, -3, 4}}});
        assert(result->rank == 2 && result->count == 4 && result->values[3] == 10);
        auto first = [device] {
            auto op = Runtime(device).prepare_source("relu(x*2+1)", {}, {{"x", {5}, {-3, -1, 0, 2, 5}}});
            auto y = op.run();
            op.write("x", {1, 2, 3, 4, 5});
            auto z = op.run();
            assert(z->values[4] == 11 && z->values[0] == 3);
            fails([&] { op.write("x", {1}); });
            fails([&] { op.write("x", {1, 2, 3, 4, std::numeric_limits<float>::infinity()}); });
            fails([&] { op.filter("gray(image)"); });
            fails([&] { (void)y.image(); });
            return y;
        }();
        assert(first->kind == FF_COMPUTE && first->rank == 1 && first->dims[0] == 5 && first->count == 5);
        const float want[]{0, 0, 1, 5, 11};
        assert(std::equal(std::begin(want), std::end(want), first->values));
        auto p = Program::load("examples/affine.ff");
        fails([&] { gpu.prepare(p, {{"x", {1, 5}, {1, 2, 3, 4, 5}}}); });
    }
    auto draw = gpu.load("examples/ball.ff", {127, 73, 4});
    auto frame = draw.run();
    assert(frame->kind == FF_SCENE && frame->depth[36 * 127 + 63] < 1 && frame->depth[0] == 1);
    auto copy = gpu.prepare_source("image", {}, Inputs::pictures({frame.image()}));
    assert(copy.run()->rgba[0] == frame->rgba[0]);
    fails([&] { draw.set_time(std::numeric_limits<float>::quiet_NaN()); });
    fails([&] { draw.set_camera({0, 0, 0}, {0, 0, 0}); });
    draw.set_time(0.5f);
    draw.set_camera({1, 1, 3}, {0, 0, 0});
    draw.filter("gray(image)").then(Program::compile("invert(image)", {57, 49}));
    auto image = draw.run();
    assert(image->kind == FF_RENDER && !image->depth && image->width == 57 && image->height == 49);
    assert(image->rgba[0] == image->rgba[1]);
    assert(frame->depth[36 * 127 + 63] < 1);
    fails([&] { draw.filter("u"); });
    copy.upload({frame.image()});
    assert(copy.run()->width == 127);
    fails([&] { copy.upload({image.image()}); });
    auto wide = gpu.prepare_source("rgb(u,v,.35)", {16384, 3}).run();
    assert(wide->width == 16384 && wide->height == 3 && wide->rgba[2] == 89);
}
#endif

int main(int argc, char **argv) try {
    check_compiler();
#ifndef FFGPU_COMPILER_ONLY
    check_native(argc > 1 ? argv[1] : "cpu");
#else
    (void)argc;
    (void)argv;
#endif
    std::cout << "C++ API passed\n";
} catch (const std::exception &e) {
    std::cerr << e.what() << '\n';
    return 1;
}
