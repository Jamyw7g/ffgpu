// Build studio.ff with -t metal --cpp studio. Only .vertices, .indices, .uniform
// and .rgba files are read at run time. The shaders and binding layout are embedded.
#include "studio.metal.hpp"
#include "../native/image_io.hpp"

namespace scene = ff_studio::metal;

static void draw(NSString *assets, NSString *png, NSString *rawDepth) {
    auto device = MTLCreateSystemDefaultDevice();
    if (!device)
        throw std::runtime_error("Missing Metal device");
    auto texture = [&](unsigned w, unsigned h, MTLPixelFormat format, bool target) {
        auto d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
        d.storageMode = target ? MTLStorageModePrivate : MTLStorageModeShared;
        d.usage = target ? MTLTextureUsage(MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead)
                         : MTLTextureUsageShaderRead;
        auto t = [device newTextureWithDescriptor:d];
        if (!t)
            throw std::runtime_error("Cannot allocate Metal texture");
        return t;
    };
    constexpr auto rgba = MTLPixelFormatRGBA8Unorm;
    constexpr auto z = MTLPixelFormatDepth32Float;
    auto buffer = [&](const char *name, std::size_t size) {
        auto b = file(assets, @(name));
        if (b.length != size)
            throw std::runtime_error("Asset size mismatch");
        auto r = [device newBufferWithBytes:b.bytes length:b.length options:MTLResourceStorageModeShared];
        if (!r)
            throw std::runtime_error("Cannot allocate Metal buffer");
        return r;
    };

    scene::Images images{};
    for (std::size_t i = 0; i < images.size(); ++i) {
        const auto &t = scene::textures[i];
        auto bytes = file(assets, @(t.file));
        if (bytes.length != std::size_t(t.width) * t.height * 4)
            throw std::runtime_error("Bad material texture");
        images[i] = texture(t.width, t.height, rgba, false);
        [images[i] replaceRegion:MTLRegionMake2D(0, 0, t.width, t.height)
                     mipmapLevel:0
                       withBytes:bytes.bytes
                     bytesPerRow:t.width * 4];
    }
    std::array<id<MTLBuffer>, scene::meshes.size()> vertices{}, indices{};
    for (std::size_t i = 0; i < scene::meshes.size(); ++i) {
        const auto &m = scene::meshes[i];
        vertices[i] = buffer(m.vertices, m.vertex_count * scene::vertex_stride);
        indices[i] = buffer(m.indices, m.index_count * sizeof(std::uint32_t));
    }
    std::array<id<MTLBuffer>, scene::draws.size()> uniforms{};
    std::array<id<MTLRenderPipelineState>, 2 * scene::programs.size()> pipelines{};
    auto pipeline = [&](const scene::Pair &program, bool blend, bool resolve) {
        NSError *error = nil;
        auto state = scene::make_pipeline(device, program, blend, resolve, &error);
        if (!state)
            throw std::runtime_error(error ? error.localizedDescription.UTF8String : "Missing function");
        return state;
    };
    for (std::size_t i = 0; i < scene::draws.size(); ++i) {
        const auto &item = scene::draws[i];
        uniforms[i] = buffer(item.uniform, scene::uniform_bytes);
        auto &p = pipelines[2 * item.program + item.blend];
        if (!p)
            p = pipeline(scene::programs[item.program], item.blend, false);
    }
    const std::array<id<MTLDepthStencilState>, 2> states{scene::make_depth_state(device, false),
                                                         scene::make_depth_state(device, true)};

    // Reuse the buffers and pipelines above on subsequent frames.
    auto queue = [device newCommandQueue];
    auto cmd = [queue commandBuffer];
    auto pass = [MTLRenderPassDescriptor new];
    auto color = pass.colorAttachments[0];
    const auto &clear = scene::clear_color;
    color.clearColor = MTLClearColorMake(clear[0], clear[1], clear[2], clear[3]);
    color.loadAction = MTLLoadActionClear;
    color.storeAction = MTLStoreActionStore;
    color.texture = texture(scene::raster_width, scene::raster_height, rgba, true);
    auto depth = pass.depthAttachment;
    depth.clearDepth = 1;
    depth.loadAction = MTLLoadActionClear;
    depth.storeAction = MTLStoreActionStore;
    depth.texture = texture(scene::raster_width, scene::raster_height, z, true);
    auto enc = [cmd renderCommandEncoderWithDescriptor:pass];
    for (std::size_t i = 0; i < scene::draws.size(); ++i) {
        const auto &item = scene::draws[i];
        scene::encode_draw(enc, item, pipelines[2 * item.program + item.blend], states[item.depth_write],
                           vertices[item.mesh], indices[item.mesh], uniforms[i], images);
    }
    [enc endEncoding];
    if (scene::needs_resolve) {
        auto highColor = color.texture, highDepth = depth.texture;
        color.texture = texture(scene::width, scene::height, rgba, true);
        depth.texture = texture(scene::width, scene::height, z, true);
        enc = [cmd renderCommandEncoderWithDescriptor:pass];
        scene::encode_resolve(enc, pipeline(scene::resolve_program, false, true),
                              scene::make_depth_state(device, true, true), highColor, highDepth);
        [enc endEncoding];
    }

    // Read back only for this command-line example.
    auto blit = [cmd blitCommandEncoder];
    constexpr unsigned row = 4 * scene::width, pitch = (row + 255u) & ~255u;
    auto copy = [&](id<MTLTexture> source) {
        auto dst = [device newBufferWithLength:pitch * scene::height options:MTLResourceStorageModeShared];
        if (!dst)
            throw std::runtime_error("Cannot allocate readback buffer");
        [blit copyFromTexture:source
                         sourceSlice:0
                         sourceLevel:0
                        sourceOrigin:MTLOriginMake(0, 0, 0)
                          sourceSize:MTLSizeMake(scene::width, scene::height, 1)
                            toBuffer:dst
                   destinationOffset:0
              destinationBytesPerRow:pitch
            destinationBytesPerImage:pitch * scene::height];
        return dst;
    };
    auto pixels = copy(color.texture), values = copy(depth.texture);
    [blit endEncoding];
    [cmd commit];
    [cmd waitUntilCompleted];
    if (cmd.error)
        throw std::runtime_error(cmd.error.localizedDescription.UTF8String);
    auto packed = [&](id<MTLBuffer> b) {
        Bytes result(row * scene::height);
        for (unsigned y = 0; y < scene::height; ++y)
            std::memcpy(result.data() + row * y, static_cast<const unsigned char *>(b.contents) + pitch * y,
                        row);
        return result;
    };
    savePNG(png, scene::width, scene::height, packed(pixels));
    if (rawDepth) {
        auto bytes = packed(values);
        createParents(rawDepth);
        if (![[NSData dataWithBytes:bytes.data() length:bytes.size()] writeToFile:rawDepth atomically:YES])
            throw std::runtime_error("Cannot save depth");
    }
    std::cout << scene::width << " x " << scene::height << ", " << scene::draws.size() << " draws\n";
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 3 || argc > 4) {
            std::cerr << "Usage: compiled-scene ASSETS OUTPUT.png [DEPTH.f32]\n";
            return 2;
        }
        try {
            draw(@(argv[1]), @(argv[2]), argc == 4 ? @(argv[3]) : nil);
        } catch (const std::exception &e) {
            std::cerr << e.what() << '\n';
            return 1;
        }
    }
}
