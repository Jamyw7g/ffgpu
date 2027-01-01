// Reuse the standalone Metal and Vulkan loaders. Test inputs are all ones.
#include "../examples/native/compute.hpp"

static id ones(NSArray *shape, unsigned index = 0) {
    if (index == shape.count)
        return @1;
    id value = ones(shape, index + 1);
    auto result = [NSMutableArray array];
    for (unsigned i = 0; i < number(shape[index]); ++i)
        [result addObject:value];
    return result;
}

static void check(const char *backend, NSString *dir, const Floats &out) {
    NSArray *values = json(dir, @"expected.json")[@"values"];
    if (values.count != out.size())
        throw std::runtime_error("Incorrect result size");
    for (unsigned i = 0; i < values.count; i++) {
        float e = [values[i] floatValue];
        if (!std::isfinite(out[i]) || std::abs(out[i] - e) > 2e-4f + 3e-4f * std::abs(e)) {
            std::cerr << "At " << i << " expected " << e << " got " << out[i] << "\n";
            throw std::runtime_error("Numerical mismatch");
        }
    }
    std::cout << backend << " OK " << dir.UTF8String << std::endl;
}

int main(int argc, const char **argv) {
    if (argc < 2)
        return 2;
    try {
        for (int i = 1; i < argc; i++)
            @autoreleasepool {
                NSString *dir = @(argv[i]);
                auto spec = json(dir, @"manifest.json");
                auto data = [NSMutableDictionary dictionary];
                for (Dict input in spec[@"inputs"])
                    if (input[@"name"])
                        data[input[@"name"]] = ones(input[@"shape"]);
                TensorPackage package(dir, spec, data);
                check("Metal", dir, metalCompute(package));
#ifdef FFGPU_VULKAN
                check("Vulkan", dir, vulkanCompute(package));
#endif
            }
    } catch (const std::exception &e) {
        std::cerr << e.what() << std::endl;
        return 1;
    }
}
