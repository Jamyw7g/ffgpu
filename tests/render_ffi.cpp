// Keep assertions active in optimized test binaries.
#ifdef NDEBUG
#undef NDEBUG
#endif
// Compile and link exactly like examples/render.cpp.
#include "ffgpu.h"
#include <array>
#include <cassert>
#include <cstring>

int main(int argc, char **argv) {
    const char *device = argc > 1 ? argv[1] : "cpu";
    std::array<uint8_t, 8> values{255, 0, 0, 127, 0, 255, 0, 255};
    FFImage input{2, 1, values.data(), values.size()};
    assert(!ffgpu_renderer_create("image", 2, 1, nullptr, 0, device));
    assert(std::strlen(ffgpu_error()) > 0);
    FFImage bad{16385, 1, values.data(), values.size()};
    assert(!ffgpu_renderer_create("image", 2, 1, &bad, 1, device));
    auto p = ffgpu_renderer_create("invert(image)", 2, 1, &input, 1, device);
    assert(p && ffgpu_renderer_device(p));
    values.fill(17); // Original memory can be reused immediately.
    std::array<uint8_t, 8> out{};
    assert(ffgpu_render(p, nullptr, out.size()) == -1);
    assert(ffgpu_render(p, out.data(), 7) == -1);
    assert(ffgpu_render(p, out.data(), out.size()) == 0);
    const std::array<uint8_t, 8> expected{0, 255, 255, 127, 255, 0, 255, 255};
    assert(out == expected);
    assert(ffgpu_renderer_write(p, &input, 1) == 0);
    assert(ffgpu_renderer_write(p, nullptr, 0) == -1);
    input.width = 1;
    input.height = 2;
    assert(ffgpu_renderer_write(p, &input, 1) == -1);
    assert(ffgpu_render(p, out.data(), out.size()) == 0);
    const std::array<uint8_t, 8> next{238, 238, 238, 17, 238, 238, 238, 17};
    assert(out == next);
    ffgpu_renderer_free(p);
    ffgpu_renderer_free(nullptr);
}
