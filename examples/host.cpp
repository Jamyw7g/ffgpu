#include "ffgpu.h"
#include <iostream>
#include <memory>
#include <vector>

int main(int argc, char **argv) {
    const uint32_t dims[] = {4};
    const float x[] = {-3, 0, 2, 4};
    FFInput input{"x", dims, 1, x, 4};
    std::unique_ptr<FFProgram, decltype(&ffgpu_free)> program(
        ffgpu_create("relu(x * 2 + 1)", &input, 1, argc > 1 ? argv[1] : "auto"), ffgpu_free);
    auto p = program.get();
    if (!p) {
        std::cerr << ffgpu_error() << '\n';
        return 1;
    }
    std::cout << ffgpu_device(p) << '\n';
    std::vector<float> y(ffgpu_output_count(p));
    const float next[] = {1, -2, 3, -4};
    for (int i = 0; i < 2; ++i) {
        if ((i && ffgpu_write(p, "x", next, 4)) || ffgpu_run(p, y.data(), y.size())) {
            std::cerr << ffgpu_error() << '\n';
            return 1;
        }
        for (float v : y) std::cout << v << ' ';
        std::cout << '\n';
        if (y != (i ? std::vector<float>{3, 0, 7, 0} : std::vector<float>{0, 1, 5, 9})) return 2;
    }
}
