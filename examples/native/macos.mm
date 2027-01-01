// An offscreen host for a trusted export directory. Build with scripts/build-native.
// The per-API examples live in metal.hpp, opengl.hpp, vulkan_*.hpp and compute.hpp.
#include "compute.hpp"
#include "image_io.hpp"
#include "opengl.hpp"
#ifdef FFGPU_VULKAN
#include "vulkan_picture.hpp"
#include "vulkan_scene.hpp"
#endif

static const char *help = R"(Usage: ffgpu-native <backend> <package-dir> [options]

  scene     -o frame.png [--time SECONDS] [--depth-raw depth.f32] [--generic]
  render    -o image.png [-i first.png] [-i second.png]
  tensor    [--data JSON|@inputs.json] [--full]

Backends: metal, opengl (graphics only))"
#ifdef FFGPU_VULKAN
                          ", vulkan"
#endif
                          "\n";

static void run(int argc, const char **argv) {
    std::string_view backend(argv[1]);
    NSString *dir = @(argv[2]);
    if (backend != "metal" && backend != "opengl" && backend != "vulkan")
        throw std::runtime_error("Unknown backend");
#ifndef FFGPU_VULKAN
    if (backend == "vulkan")
        throw std::runtime_error("Rebuild with scripts/build-native --vulkan");
#endif
    Dict spec = json(dir, @"manifest.json");
    bool generic = false, full = false;
    NSString *output = nil, *depth = nil;
    NSMutableArray *inputs = [NSMutableArray array];
    Dict data = nil;
    std::optional<float> time;
    for (int i = 3; i < argc; ++i) {
        std::string_view flag(argv[i]);
        auto argument = [&]() {
            if (++i == argc)
                throw std::runtime_error("Missing option value");
            return argv[i];
        };
        if (flag == "-o")
            output = @(argument());
        else if (flag == "--depth-raw")
            depth = @(argument());
        else if (flag == "-i")
            [inputs addObject:@(argument())];
        else if (flag == "--generic")
            generic = true;
        else if (flag == "--full")
            full = true;
        else if (flag == "--time") {
            const char *text = argument();
            char *end = nullptr;
            time = std::strtof(text, &end);
            if (text == end || *end || !std::isfinite(*time))
                throw std::runtime_error("Invalid --time");
        } else if (flag == "--data") {
            NSString *arg = @(argument());
            auto raw = [arg hasPrefix:@"@"] ? [NSData dataWithContentsOfFile:[arg substringFromIndex:1]]
                                            : [arg dataUsingEncoding:NSUTF8StringEncoding];
            if (!raw)
                throw std::runtime_error("Cannot read --data file");
            data = parseJSON(raw);
        } else
            throw std::runtime_error("Unknown option " + std::string(flag));
    }
    bool scene = [spec[@"kind"] isEqual:@"scene"], picture = [spec[@"kind"] isEqual:@"render"];
    if ((time || depth || generic) && !scene)
        throw std::runtime_error("Only scenes have time, depth and --generic");
    if (inputs.count && !picture)
        throw std::runtime_error("Only 2D programs accept -i");
    if (!scene && !picture) {
        if (output)
            throw std::runtime_error("Tensor output is printed to stdout");
        if (backend == "opengl")
            throw std::runtime_error("OpenGL compute requires 4.3. macOS CGL provides 4.1.");
        TensorPackage p(dir, spec, data ?: @{});
        Floats values;
#ifdef FFGPU_VULKAN
        if (backend == "vulkan")
            values = vulkanCompute(p);
        else
#endif
            values = metalCompute(p);
        auto result = [NSMutableArray array];
        auto count = full ? values.size() : std::min<size_t>(16, values.size());
        for (size_t i = 0; i < count; ++i) {
            if (!std::isfinite(values[i]))
                throw std::runtime_error("Cannot serialize non-finite output as JSON");
            [result addObject:@(values[i])];
        }
        auto obj = @{
            @"shape" : spec[@"output"][@"shape"],
            @"values" : result,
            @"truncated" : @(count < values.size())
        };
        auto encoded = [NSJSONSerialization dataWithJSONObject:obj options:NSJSONWritingSortedKeys error:nil];
        std::cout.write((const char *)encoded.bytes, encoded.length) << '\n';
        return;
    }
    if (data || full)
        throw std::runtime_error("Only tensors accept --data and --full");
    if (!output.length || ![output.pathExtension.lowercaseString isEqual:@"png"])
        throw std::runtime_error("Provide an output PNG with -o");
    if (depth && [depth.stringByStandardizingPath isEqual:output.stringByStandardizingPath])
        throw std::runtime_error("Choose separate paths for color and depth");

    Frame frame;
    if (scene) {
        ScenePackage p(dir, spec, generic, time);
        if (backend == "metal")
            frame = metalScene(p);
        if (backend == "opengl")
            frame = glScene(p);
#ifdef FFGPU_VULKAN
        if (backend == "vulkan")
            frame = vulkanScene(p);
#endif
    } else {
        auto images = [NSMutableArray array];
        for (NSString *path in inputs)
            [images addObject:openImage(path)];
        PicturePackage p(dir, spec, images);
        if (backend == "metal")
            frame.rgba = metalPicture(p);
        if (backend == "opengl")
            frame.rgba = glPicture(p);
#ifdef FFGPU_VULKAN
        if (backend == "vulkan")
            frame.rgba = vulkanPicture(p);
#endif
    }
    unsigned w = number(spec[@"output"][@"width"]), h = number(spec[@"output"][@"height"]);
    savePNG(output, w, h, frame.rgba);
    if (depth) {
        createParents(depth);
        auto raw = [NSData dataWithBytes:frame.depth.data() length:frame.depth.size() * sizeof(float)];
        if (![raw writeToFile:depth atomically:YES])
            throw std::runtime_error("Could not write raw depth");
    }
    std::cout << backend << " " << w << "x" << h << " " << output.UTF8String << '\n';
}

int main(int argc, const char **argv) {
    if (argc < 3 || std::string_view(argv[1]) == "--help") {
        std::cout << help;
        return argc > 1 && std::string_view(argv[1]) == "--help" ? 0 : 2;
    }
    @autoreleasepool {
        try {
            @try {
                run(argc, argv);
            } @catch (NSException *e) {
                std::cerr << "Invalid package or arguments. " << e.reason.UTF8String << '\n';
                return 1;
            }
        } catch (const std::exception &e) {
            std::cerr << e.what() << '\n';
            return 1;
        }
    }
    return 0;
}
