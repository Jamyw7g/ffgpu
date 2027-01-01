// Draw a picture, pass the pixels to a second program, then save a PNG.
#include "ffgpu.h"
#include <iostream>
#include <memory>
#include <vector>

using Renderer = std::unique_ptr<FFRenderer, decltype(&ffgpu_renderer_free)>;

int main(int argc, char **argv) {
    const char *path = argc > 1 ? argv[1] : "out/badge.png";
    const char *device = argc > 2 ? argv[2] : "auto";
    constexpr uint32_t width = 512, height = 512;
    Renderer source(ffgpu_renderer_create(
        "mix(rgb8(22,41,97),rgb8(249,108,73),.45*u+.55*v)",
        width, height, nullptr, 0, device), ffgpu_renderer_free);
    std::vector<uint8_t> pixels(width * height * 4);
    if (!source || ffgpu_render(source.get(), pixels.data(), pixels.size())) {
        std::cerr << ffgpu_error() << '\n';
        return 1;
    }
    FFImage image{width, height, pixels.data(), pixels.size()};
    Renderer badge(ffgpu_renderer_create(
        "sun = opacity(rgb8(255,222,139), circle(.63,.41,.13))\n"
        "opacity(over(sun, image), circle(.5,.5,.47))",
        width, height, &image, 1, device), ffgpu_renderer_free);
    if (!badge || ffgpu_render_png(badge.get(), path)) {
        std::cerr << ffgpu_error() << '\n';
        return 1;
    }
    std::cout << ffgpu_renderer_device(badge.get()) << "  " << path << '\n';
}
