// Build-time use only. No device, GPU driver or runtime session is required.
#include "ffgpu.hpp"
#include <iostream>

int main(int argc, char **argv) try {
    const char *file = argc > 1 ? argv[1] : "examples/affine.ff";
    const char *targets = argc > 2 ? argv[2] : "metal,vulkan";
    auto program = ffgpu::Program::load(file);
    if (argc > 3) {
        if (argc > 4)
            program.export_cpp(argv[4], targets, argv[3]);
        else
            program.export_to(targets, argv[3]);
        std::cout << "Wrote " << argv[3] << "/manifest.json\n";
    } else {
        auto package = program.emit(targets);
        for (size_t i = 0; i < package.size(); ++i) {
            const FFFile part = package[i];
            std::cout << part.name << "  " << part.size << " bytes\n";
        }
        // Use the manifest to find the correct entry points, stages and bindings.
        std::cout << package.text("manifest.json") << '\n';
    }
} catch (const std::exception &e) {
    std::cerr << e.what() << '\n';
    return 1;
}
