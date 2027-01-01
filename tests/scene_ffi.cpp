// Keep assertions active in optimized test binaries.
#ifdef NDEBUG
#undef NDEBUG
#endif
#include "ffgpu.h"
#include <array>
#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstring>

int main(int argc, char **argv) {
    const char *device = argc > 1 ? argv[1] : "cpu";
    const int w = 125, h = 97;
    assert(!ffgpu_scene_load(nullptr, w, h, device));
    assert(!ffgpu_scene_create("draw()", nullptr, w, h, device));
    assert(std::strlen(ffgpu_error()) > 0);
    auto s = ffgpu_scene_create("draw(model(\"models/vase.glb\"))", "examples", w, h, device);
    assert(s && ffgpu_scene_device(s));
    std::array<uint8_t, w*h*4> pixels{};
    std::array<float, w*h> z{};
    assert(ffgpu_scene_render(nullptr, pixels.data(), pixels.size(), nullptr, 0) == -1);
    assert(ffgpu_scene_render(s, pixels.data(), pixels.size()-1, nullptr, 0) == -1);
    assert(ffgpu_scene_render(s, pixels.data(), pixels.size(), z.data(), z.size()-1) == -1);
    assert(ffgpu_scene_render(s, pixels.data(), pixels.size(), z.data(), z.size()) == 0);
    assert(z[0] == 1.f && z[w*(h/2)+w/2] < 1.f);
    auto first = pixels;
    float eye[]{-1, .65f, 3}, target[]{0,0,0};
    assert(ffgpu_scene_set_camera(s, nullptr, target) == -1);
    assert(ffgpu_scene_set_camera(s, target, target) == -1);
    assert(ffgpu_scene_set_camera(s, eye, target) == 0);
    assert(ffgpu_scene_render(s,pixels.data(),pixels.size(),nullptr,0)==0 && pixels!=first);
    ffgpu_scene_free(s);
    s = ffgpu_scene_load("examples/wave.ff", w, h, device);
    assert(s && ffgpu_scene_render(s, first.data(), first.size(), nullptr, 0)==0);
    assert(ffgpu_scene_set_time(s,NAN) == -1);
    assert(ffgpu_scene_set_time(s,1.5f) == 0);
    assert(ffgpu_scene_render(s,pixels.data(),pixels.size(),z.data(),z.size()) == 0 && pixels!=first);
    assert(ffgpu_scene_render_png(s,"out/3d/ffi.png","out/3d/ffi-depth.png")==0);
    ffgpu_scene_free(s);
    ffgpu_scene_free(nullptr);
}
