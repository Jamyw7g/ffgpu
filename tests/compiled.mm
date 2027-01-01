// Exercise generated encoders without a manifest, FFGPU or intermediate CPU readback.
#include "predict.metal.hpp"
#include "gradient.metal.hpp"
#include "invert.metal.hpp"
#include <cmath>
#include <cstdio>
#include <cstring>
#include <stdexcept>

namespace op = ff_predict::metal;
namespace picture = ff_gradient::metal;
namespace filter = ff_invert::metal;

static void check(bool ok, const char *message) {
    if (!ok)
        throw std::runtime_error(message);
}

static void run(id<MTLDevice> device) {
    check(device != nil, "No Metal device");
    auto queue = [device newCommandQueue];
    auto command = [queue commandBuffer];
    NSError *error = nil;
    op::Pipelines kernels{};
    check(op::make_pipelines(device, kernels, &error), "Compute pipelines");
    op::Buffers buffers{};
    for (std::size_t i = 0; i < op::slot_bytes.size(); ++i) {
        buffers[i] = [device newBufferWithLength:op::slot_bytes[i] options:MTLResourceStorageModeShared];
        check(buffers[i] != nil, "Buffer allocation");
    }
    for (const auto &input : op::inputs) {
        check(input.literal && sizeof(float) * input.count <= op::slot_bytes[input.slot], "Missing literal");
        std::memcpy([buffers[input.slot] contents], input.literal, input.count * sizeof(float));
    }
    auto enc = [command computeCommandEncoder];
    op::encode(enc, kernels, buffers);
    [enc endEncoding];

    // Render a gradient and pass its texture straight to another generated program.
    auto gradient = picture::make_pipeline(device, &error);
    auto invert = filter::make_pipeline(device, &error);
    check(gradient && invert, "Picture pipelines");
    static_assert(picture::width == filter::width && picture::height == filter::height);
    static_assert(picture::inputs.empty() && filter::inputs.size() == 1);
    auto target = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                     width:picture::width
                                                                    height:picture::height
                                                                 mipmapped:NO];
    target.storageMode = MTLStorageModeShared;
    target.usage = MTLTextureUsage(MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead);
    auto a = [device newTextureWithDescriptor:target];
    auto b = [device newTextureWithDescriptor:target];
    check(a && b, "Image allocation");
    auto pass = [MTLRenderPassDescriptor new];
    auto color = pass.colorAttachments[0];
    color.loadAction = MTLLoadActionDontCare;
    color.storeAction = MTLStoreActionStore;
    color.texture = a;
    auto draw = [command renderCommandEncoderWithDescriptor:pass];
    picture::encode(draw, gradient, {});
    [draw endEncoding];
    color.texture = b;
    draw = [command renderCommandEncoderWithDescriptor:pass];
    filter::encode(draw, invert, {a});
    [draw endEncoding];
    [command commit];
    [command waitUntilCompleted];
    check(command.status == MTLCommandBufferStatusCompleted, "Metal command failed");

    // softmax(relu(x @ w + b)), with logits [5, 1] and [0, 3].
    const float expected[] = {0.98201379f, 0.01798621f, 0.04742587f, 0.95257413f};
    static_assert(op::output_bytes == sizeof(expected));
    const auto values = static_cast<const float *>([buffers[op::output_slot] contents]);
    for (std::size_t i = 0; i < 4; ++i)
        check(std::abs(values[i] - expected[i]) < 1e-5f, "Matrix or softmax result differs");
    std::uint8_t pixel[4]{};
    [b getBytes:pixel
        bytesPerRow:4
         fromRegion:MTLRegionMake2D(picture::width / 2, picture::height / 2, 1, 1)
        mipmapLevel:0];
    check(std::abs(int(pixel[0]) - 127) <= 1 && std::abs(int(pixel[1]) - 127) <= 1 && pixel[2] == 166 &&
              pixel[3] == 255,
          "Picture chain result differs");
    std::printf("%zu compute dispatches and two linked image passes passed\n", kernels.size());
}

int main() {
    @autoreleasepool {
        try {
            run(MTLCreateSystemDefaultDevice());
        } catch (const std::exception &e) {
            std::fprintf(stderr, "%s\n", e.what());
            return 1;
        }
    }
}
