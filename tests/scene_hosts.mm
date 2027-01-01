// Compare the standalone native example with the reference rasterizer.
#include "../examples/native/metal.hpp"
#include "../examples/native/opengl.hpp"
#ifdef FFGPU_VULKAN
#include "../examples/native/vulkan_scene.hpp"
#endif

static void check(const ScenePackage &s, const char *backend, const Frame &frame) {
    auto dir = s.dir;
    auto &rgba = frame.rgba;
    auto &depth = frame.depth;
    NSData *ref = file(dir, @"expected.rgba"), *zref = file(dir, @"expected.depth");
    unsigned pixels = s.width * s.height;
    if (ref.length != 4 * pixels || zref.length != 4 * pixels)
        throw std::runtime_error("Bad reference size");
    auto expected = (const uint8_t *)ref.bytes;
    auto z = (const float *)zref.bytes;
    unsigned bad = 0, badZ = 0;
    double sum = 0;
    for (unsigned i = 0; i < pixels; ++i) {
        int e = 0;
        for (unsigned k = 4 * i; k < 4 * i + 4; ++k) {
            int delta = std::abs(rgba[k] - expected[k]);
            e = std::max(e, delta);
            sum += delta;
        }
        bad += e > 3;
        badZ += std::abs(depth[i] - z[i]) > 2e-5f;
        if (!std::isfinite(depth[i]) || depth[i] < 0 || depth[i] > 1)
            throw std::runtime_error("Invalid depth");
    }
    double mean = sum / (4 * pixels);
    std::cout << backend << " " << dir.UTF8String << " color=" << bad << " depth=" << badZ << " mean=" << mean
              << std::endl;
    if (bad > pixels / 200 || badZ > pixels / 200 || mean > 1.)
        throw std::runtime_error("CPU mismatch");
}

int main(int argc, const char **argv) {
    bool generic = false, hlsl = false;
    int start = 1;
    while (start < argc && std::string_view(argv[start]).starts_with("--")) {
        std::string_view option(argv[start++]);
        if (option == "--generic")
            generic = true;
#ifdef FFGPU_VULKAN
        else if (option == "--hlsl")
            hlsl = true;
#endif
        else
            return 2;
    }
    if (start == argc)
        return 2;
    try {
        for (int i = start; i < argc; ++i)
            @autoreleasepool {
                auto dir = @(argv[i]);
                ScenePackage s(dir, json(dir, @"manifest.json"), generic);
                if (!hlsl) {
                    check(s, "Metal", metalScene(s));
                    check(s, "OpenGL", glScene(s));
                }
#ifdef FFGPU_VULKAN
                if (hlsl)
                    s.selectShader = [](Dict part, NSString *) -> Dict {
                        Dict dx = shader(part, @"d3d");
                        return
                            @{@"entry" : dx[@"entry"], @"file" : [dx[@"file"] stringByAppendingString:@".spv"]};
                    };
                check(s, hlsl ? "Vulkan-DXC" : "Vulkan", vulkanScene(s));
#endif
            }
    } catch (const std::exception &e) {
        std::cerr << e.what() << std::endl;
        return 1;
    }
}
