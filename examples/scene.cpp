// From the project root: target/scene-example examples/studio.ff out/scene.png
#include "ffgpu.h"
#include <cstdio>
#include <memory>
int main(int argc, char **argv) {
    const char *input = argc > 1 ? argv[1] : "examples/studio.ff";
    const char *output = argc > 2 ? argv[2] : "out/scene.png";
    const char *device = argc > 3 ? argv[3] : "auto";
    std::unique_ptr<FFScene, decltype(&ffgpu_scene_free)> scene(
        ffgpu_scene_load(input, 1280, 768, device), ffgpu_scene_free);
    if (!scene || ffgpu_scene_set_time(scene.get(), 0.35f) ||
        ffgpu_scene_render_png(scene.get(), output, nullptr)) {
        std::fprintf(stderr, "%s\n", ffgpu_error());
        return 1;
    }
    std::printf("%s  %s\n", ffgpu_scene_device(scene.get()), output);
}
