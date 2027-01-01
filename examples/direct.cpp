// The same C++17 application works on each native platform. No API-specific headers.
#include "ffgpu.hpp"
#include <iostream>

int main(int argc, char **argv) try {
    ffgpu::Runtime gpu(argc > 1 ? argv[1] : "auto");
    std::cout << gpu.device() << '\n';

    auto affine = ffgpu::Program::load("examples/affine.ff");
    auto op = gpu.prepare(affine, {{"x", {-3, -1, 0, 2, 5}}});
    auto first = op.run();
    op.write("x", {1, 2, 3, 4, 5});
    auto next = op.run();
    for (size_t i = 0; i < next->count; ++i)
        std::cout << first->values[i] << " -> " << next->values[i] << '\n';

    auto image = gpu.eval("rgb(u, v, 0.35)", {640, 360});
    std::cout << "Blue " << int(image->rgba[2]) << '\n';

    auto ball = ffgpu::Program::load("examples/ball.ff", {640, 360});
    auto scene = gpu.prepare(ball);
    auto frame = scene.run();
    std::cout << "Center depth " << frame->depth[180 * 640 + 320] << '\n';
    // Add a post-processing pass. Future frames stay on the GPU until the final readback.
    scene.filter("gray(image)");
    auto gray = scene.run();
    std::cout << "First pixel " << int(gray->rgba[0]) << '\n';

    // Optional. Export exactly the same programs for an existing native host.
    if (argc > 2) {
        affine.export_to(argv[2], "out/direct-example/affine");
        ball.export_to(argv[2], "out/direct-example/ball");
    }
} catch (const std::exception &e) {
    std::cerr << e.what() << '\n';
    return 1;
}
