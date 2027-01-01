// Exercise exactly the loaders used by examples/native/macos.mm.
#include "../examples/native/metal.hpp"
#include "../examples/native/opengl.hpp"
#ifdef FFGPU_VULKAN
#include "../examples/native/vulkan_picture.hpp"
#endif

static void check(const PicturePackage &f, const char *api, const Bytes &rgba) {
    auto dir = f.dir;
    NSData *ref = file(dir, @"expected.rgba");
    if (ref.length != 4 * f.width * f.height)
        throw std::runtime_error("Bad reference size");
    auto expected = (const uint8_t *)ref.bytes;
    int maximum = 0;
    for (size_t i = 0; i < ref.length; ++i)
        maximum = std::max(maximum, std::abs(rgba[i] - expected[i]));
    std::cout << api << " " << dir.UTF8String << " max=" << maximum << std::endl;
    if (maximum > 2)
        throw std::runtime_error("Pixels do not match CPU");
}

int main(int argc, const char **argv) {
    if (argc < 2)
        return 2;
    try {
        for (int i = 1; i < argc; i++)
            @autoreleasepool {
                NSString *dir = @(argv[i]);
                NSMutableArray *images = [NSMutableArray array];
                for (Dict item in parseJSON(file(dir, @"images.json"))) {
                    [images addObject:@{
                        @"width" : item[@"width"],
                        @"height" : item[@"height"],
                        @"rgba" : file(dir, item[@"file"])
                    }];
                }
                PicturePackage fixture(dir, json(dir, @"manifest.json"), images);
                check(fixture, "Metal", metalPicture(fixture));
                check(fixture, "OpenGL", glPicture(fixture));
#ifdef FFGPU_VULKAN
                check(fixture, "Vulkan", vulkanPicture(fixture));
#endif
            }
    } catch (const std::exception &e) {
        std::cerr << e.what() << std::endl;
        return 1;
    }
}
