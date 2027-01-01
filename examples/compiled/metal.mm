// Compile affine.ff with -t metal --cpp affine, then include that directory.
#import "affine.metal.hpp"
#include <cstdio>
#include <cstring>

namespace op = ff_affine::metal;

int main() {
    @autoreleasepool {
        auto device = MTLCreateSystemDefaultDevice();
        if (!device)
            return 1;
        auto queue = [device newCommandQueue];
        op::Pipelines pipelines{};
        NSError *error = nil;
        if (!op::make_pipelines(device, pipelines, &error)) {
            NSLog(@"Pipeline creation failed: %@", error);
            return 2;
        }
        op::Buffers buffers{};
        for (std::size_t i = 0; i < buffers.size(); ++i) {
            buffers[i] = [device newBufferWithLength:op::slot_bytes[i] options:MTLResourceStorageModeShared];
            if (!buffers[i])
                return 3;
        }

        const float x[] = {-3, -1, 0, 2, 5};
        static_assert(sizeof(x) == op::output_bytes && op::inputs[0].count == 5);
        std::memcpy([buffers[op::inputs[0].slot] contents], x, sizeof(x));
        auto command = [queue commandBuffer];
        auto encoder = [command computeCommandEncoder];
        op::encode(encoder, pipelines, buffers);
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted)
            return 4;

        auto y = static_cast<const float *>([buffers[op::output_slot] contents]);
        for (std::size_t i = 0; i < op::output_bytes / sizeof(float); ++i)
            std::printf("%g%c", y[i], i + 1 == op::output_bytes / sizeof(float) ? '\n' : ' ');
        return 0;
    }
}
