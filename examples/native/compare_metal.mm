// Compare the default and tuned FFGPU map to two hand-written MSL kernels.
// See docs/backends.md. All dispatches use exactly the same buffers and Metal queue.
#include "metal.hpp"

constexpr unsigned count = 1u << 22, batch = 8, rounds = 32;
struct Task {
    NSString *name, *schedule;
    id<MTLComputePipelineState> pipeline;
    MTLSize grid, threads;
    std::vector<double> samples;
};

static void benchmark(NSString *base, NSString *tuned) {
    auto device = MTLCreateSystemDefaultDevice();
    if (!device)
        throw std::runtime_error("No Metal device");
    auto queue = [device newCommandQueue];
    std::vector<Task> tasks;
    auto add = [&](NSString *name, NSString *schedule, NSString *dir, Dict code, MTLSize grid,
                   MTLSize threads) {
        auto fn = metalFunction(device, dir, code);
        NSError *error = nil;
        auto pipeline = [device newComputePipelineStateWithFunction:fn error:&error];
        if (!pipeline)
            throw std::runtime_error(error.localizedDescription.UTF8String);
        tasks.push_back({name, schedule, pipeline, grid, threads, {}});
    };
    auto generated = [&](NSString *title, NSString *dir) {
        Dict m = json(dir, @"manifest.json");
        if ([m[@"stages"] count] != 1 || [m[@"inputs"] count] != 2 || [m[@"slot_bytes"] count] != 3 ||
            number(m[@"output"][@"bytes"]) != count * 4)
            throw std::runtime_error("Build examples/map.ff first");
        Dict stage = m[@"stages"][0];
        if ([stage[@"bindings"] count] != 3 || [stage[@"metal_threadgroup_bytes"] count] != 0)
            throw std::runtime_error("Unexpected map bindings");
        for (unsigned i = 0; i < 3; ++i) {
            Dict binding = stage[@"bindings"][i];
            if (number(binding[@"slot"]) != i || number(binding[@"binding"]) != i ||
                number(binding[@"bytes"]) != count * 4)
                throw std::runtime_error("Unexpected buffer layout");
        }
        auto size = [](NSArray *v) { return MTLSizeMake(number(v[0]), number(v[1]), number(v[2])); };
        add(title, stage[@"name"], dir, shader(stage, @"metal"), size(stage[@"dispatch"]),
            size(stage[@"workgroup"]));
    };
    generated(@"ffgpu_static", base);
    generated(@"ffgpu_tuned", tuned);
    for (unsigned lanes : {1u, 4u}) {
        NSString *entry = lanes == 1 ? @"scalar_map" : @"vector_map";
        add(entry, [NSString stringWithFormat:@"map-128x%u", lanes], @"examples/native",
            @{@"file" : @"map.metal", @"entry" : entry}, MTLSizeMake(count / (128 * lanes), 1, 1),
            MTLSizeMake(128, 1, 1));
    }

    std::array<id<MTLBuffer>, 3> buffers;
    for (auto &b : buffers) {
        b = [device newBufferWithLength:4 * count options:MTLResourceStorageModeShared];
        if (!b)
            throw std::runtime_error("Buffer allocation failed");
    }
    auto x = static_cast<float *>(buffers[0].contents);
    auto y = static_cast<float *>(buffers[1].contents);
    auto output = static_cast<float *>(buffers[2].contents);
    for (int i = 0; i < (int)count; i++) {
        x[i] = float(i % 257 - 128) / 128;
        y[i] = float(i % 239 - 119) / 128;
    }
    auto dispatch = [&](const Task &task, unsigned iterations) {
        auto cmd = [queue commandBuffer];
        auto enc = [cmd computeCommandEncoder];
        [enc setComputePipelineState:task.pipeline];
        for (unsigned i = 0; i < 3; ++i)
            [enc setBuffer:buffers[i] offset:0 atIndex:i];
        for (unsigned i = 0; i < iterations; ++i)
            [enc dispatchThreadgroups:task.grid threadsPerThreadgroup:task.threads];
        [enc endEncoding];
        [cmd commit];
        [cmd waitUntilCompleted];
        if (cmd.error)
            throw std::runtime_error(cmd.error.localizedDescription.UTF8String);
        double us = (cmd.GPUEndTime - cmd.GPUStartTime) * 1e6 / iterations;
        if (!(us > 0))
            throw std::runtime_error("Metal GPU time unavailable");
        return us;
    };
    for (auto &task : tasks) {
        std::fill_n(output, count, NAN);
        dispatch(task, 1);
        for (unsigned i = 0; i < count; ++i)
            if (output[i] != std::max(2 * x[i] + y[i], 0.f))
                throw std::runtime_error("Incorrect output at index " + std::to_string(i));
    }
    // Rotate the first task each round. Discard two complete warm-up rotations.
    for (unsigned round = 0; round < rounds + 8; ++round) {
        for (unsigned i = 0; i < tasks.size(); ++i)
            @autoreleasepool {
                auto &task = tasks[(round + i) % tasks.size()];
                double us = dispatch(task, batch);
                if (round >= 8)
                    task.samples.push_back(us);
            }
    }
    auto results = [NSMutableArray array];
    for (auto &task : tasks) {
        auto samples = [NSMutableArray array];
        for (double t : task.samples)
            [samples addObject:@(t)];
        auto &s = task.samples;
        std::sort(s.begin(), s.end());
        double median = (s[rounds / 2 - 1] + s[rounds / 2]) / 2;
        [results addObject:@{
            @"name" : task.name,
            @"schedule" : task.schedule,
            @"median_us" : @(median),
            @"min_us" : @(s.front()),
            @"max_us" : @(s.back()),
            @"samples_us" : samples
        }];
    }
    auto report = @{
        @"device" : device.name,
        @"os" : NSProcessInfo.processInfo.operatingSystemVersionString,
        @"timer" : @"Metal command buffer GPU duration divided by dispatch count",
        @"program" : @"relu(2*x+y)",
        @"dtype" : @"f32",
        @"elements" : @(count),
        @"verified_all" : @YES,
        @"batch" : @(batch),
        @"warmup" : @8,
        @"rounds" : @(rounds),
        @"results" : results
    };
    auto json = [NSJSONSerialization dataWithJSONObject:report
                                                options:NSJSONWritingSortedKeys | NSJSONWritingPrettyPrinted
                                                  error:nil];
    std::cout.write((const char *)json.bytes, json.length) << '\n';
}

int main(int argc, const char **argv) {
    if (argc != 3) {
        std::cerr << "Usage: compare-metal out/map-static out/map-tuned\n";
        return 2;
    }
    @autoreleasepool {
        try {
            benchmark(@(argv[1]), @(argv[2]));
        } catch (const std::exception &e) {
            std::cerr << e.what() << '\n';
            return 1;
        }
    }
    return 0;
}
