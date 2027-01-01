// Load flat f32 slots. Do not assume that a temporary slot's capacity
// equals the size of the logical tensor using it.
#pragma once
#include "package.hpp"
#include "metal.hpp"
#ifdef FFGPU_VULKAN
#include "vulkan.hpp"
#endif

using Floats = std::vector<float>;

struct TensorPackage {
    NSString *dir;
    Dict spec;
    std::vector<unsigned> sizes;
    std::vector<Floats> inputs;
    unsigned output, elements;
    TensorPackage(NSString *path, Dict m, Dict data) : dir(path), spec(m) {
        if (number(m[@"version"]) != 1 || ![m[@"dtype"] isEqual:@"f32"] ||
            ![m[@"layout"] isEqual:@"row-major"] || ![data isKindOfClass:NSDictionary.class])
            throw std::runtime_error("Expected a v1 tensor package and a JSON input object");
        for (NSNumber *bytes in m[@"slot_bytes"]) {
            unsigned n = number(bytes);
            if (!n || n % 4 || n > (128u << 20))
                throw std::runtime_error("Invalid slot size");
            sizes.push_back(n);
        }
        inputs.resize(sizes.size());
        NSMutableSet *names = [NSMutableSet set];
        for (Dict t in m[@"inputs"]) {
            unsigned slot = number(t[@"slot"]);
            auto &values = inputs.at(slot);
            NSArray *shape = t[@"shape"];
            if (NSArray *literal = t[@"values"]) {
                for (NSNumber *v in literal)
                    values.push_back(v.floatValue);
            } else {
                NSString *key = t[@"name"];
                [names addObject:key];
                if (!data[key])
                    throw std::runtime_error("Missing --data entry for " + std::string(key.UTF8String));
                flatten(data[key], shape, 0, values);
            }
            size_t n = 1;
            for (NSNumber *d in shape)
                n *= number(d);
            if (values.size() != n || n * 4 > sizes.at(slot))
                throw std::runtime_error("Invalid tensor size");
        }
        for (NSString *key in data)
            if (![names containsObject:key])
                throw std::runtime_error("Unknown input " + std::string(key.UTF8String));
        output = number(m[@"output"][@"slot"]);
        elements = number(m[@"output"][@"bytes"]) / 4;
        if (!elements || elements * 4 > sizes.at(output))
            throw std::runtime_error("Bad output slot");
        for (Dict stage in m[@"stages"]) {
            for (Dict b in stage[@"bindings"]) {
                if (number(b[@"bytes"]) > sizes.at(number(b[@"slot"])))
                    throw std::runtime_error("Binding exceeds slot size");
            }
        }
    }

    static void flatten(id value, NSArray *shape, unsigned i, Floats &out) {
        if (i == shape.count) {
            if (![value isKindOfClass:NSNumber.class] ||
                CFGetTypeID((__bridge CFTypeRef)value) == CFBooleanGetTypeID() ||
                !std::isfinite([value floatValue]))
                throw std::runtime_error("Expected a finite f32 value");
            out.push_back([value floatValue]);
        } else {
            if (![value isKindOfClass:NSArray.class] || [value count] != number(shape[i]))
                throw std::runtime_error("Input shape does not match manifest.inputs");
            for (id item in value)
                flatten(item, shape, i + 1, out);
        }
    }
    void seed(unsigned slot, void *dst) const {
        const auto &values = inputs.at(slot);
        if (!values.empty())
            memcpy(dst, values.data(), values.size() * sizeof(float));
    }
};

static inline Floats metalCompute(const TensorPackage &p) {
    auto device = MTLCreateSystemDefaultDevice();
    if (!device)
        throw std::runtime_error("No Metal device");
    auto queue = [device newCommandQueue];
    auto command = [queue commandBuffer];
    std::vector<id<MTLBuffer>> buffers;
    for (unsigned size : p.sizes) {
        auto buf = [device newBufferWithLength:size options:MTLResourceStorageModeShared];
        if (!buf)
            throw std::runtime_error("Metal buffer allocation failed");
        p.seed((unsigned)buffers.size(), buf.contents);
        buffers.push_back(buf);
    }
    auto size3 = [](NSArray *v) { return MTLSizeMake(number(v[0]), number(v[1]), number(v[2])); };
    for (Dict stage in p.spec[@"stages"]) {
        auto entry = metalFunction(device, p.dir, shader(stage, @"metal"));
        NSError *error = nil;
        auto pipeline = [device newComputePipelineStateWithFunction:entry error:&error];
        if (!pipeline)
            throw std::runtime_error(error.localizedDescription.UTF8String);
        auto encoder = [command computeCommandEncoder];
        [encoder setComputePipelineState:pipeline];
        for (Dict b in stage[@"bindings"]) {
            [encoder setBuffer:buffers.at(number(b[@"slot"])) offset:0 atIndex:number(b[@"binding"])];
        }
        unsigned index = 0;
        for (NSNumber *bytes in stage[@"metal_threadgroup_bytes"])
            [encoder setThreadgroupMemoryLength:number(bytes) atIndex:index++];
        [encoder dispatchThreadgroups:size3(stage[@"dispatch"])
                threadsPerThreadgroup:size3(stage[@"workgroup"])];
        [encoder endEncoding];
    }
    [command commit];
    [command waitUntilCompleted];
    if (command.error)
        throw std::runtime_error(command.error.localizedDescription.UTF8String);
    auto result = static_cast<const float *>(buffers.at(p.output).contents);
    return Floats(result, result + p.elements);
}

#ifdef FFGPU_VULKAN
static inline Floats vulkanCompute(const TensorPackage &p) {
    VulkanHost host(vk::QueueFlagBits::eCompute);
    auto &device = host.device;
    std::vector<vk::Buffer> buffers;
    std::vector<vk::DeviceMemory> memory;
    for (unsigned size : p.sizes) {
        auto [buf, mem] = host.buffer(size, vk::BufferUsageFlagBits::eStorageBuffer);
        p.seed((unsigned)buffers.size(), device->mapMemory(mem, 0, size));
        device->unmapMemory(mem);
        buffers.push_back(buf);
        memory.push_back(mem);
    }

    // Keep every pipeline and set alive through one ordered submission.
    struct Resources {
        vk::UniqueDescriptorSetLayout layout;
        vk::UniquePipelineLayout pipelineLayout;
        vk::UniquePipeline pipeline;
        vk::UniqueDescriptorPool pool;
    };
    std::vector<Resources> resources;
    auto cmds = device->allocateCommandBuffersUnique({*host.commandPool, vk::CommandBufferLevel::ePrimary, 1});
    auto cmd = *cmds.front();
    cmd.begin(vk::CommandBufferBeginInfo{});
    constexpr auto storage = vk::DescriptorType::eStorageBuffer;
    constexpr auto compute = vk::ShaderStageFlagBits::eCompute;
    constexpr auto stageFlag = vk::PipelineStageFlagBits::eComputeShader;
    for (Dict stage in p.spec[@"stages"]) {
        auto &r = resources.emplace_back();
        Dict code = shader(stage, @"vulkan");
        auto module = host.module(file(p.dir, code[@"file"]));
        std::vector<vk::DescriptorSetLayoutBinding> desc;
        for (Dict b in stage[@"bindings"])
            desc.emplace_back(number(b[@"binding"]), storage, 1, compute);
        r.layout = device->createDescriptorSetLayoutUnique({{}, desc});
        r.pipelineLayout = device->createPipelineLayoutUnique({{}, 1, &*r.layout});
        vk::PipelineShaderStageCreateInfo cs({}, compute, *module, [code[@"entry"] UTF8String]);
        r.pipeline = device->createComputePipelineUnique({}, {{}, cs, *r.pipelineLayout}).value;
        vk::DescriptorPoolSize count(storage, (uint32_t)desc.size());
        r.pool = device->createDescriptorPoolUnique({{}, 1, 1, &count});
        auto set = device->allocateDescriptorSets({*r.pool, 1, &*r.layout})[0];
        for (Dict b in stage[@"bindings"]) {
            vk::DescriptorBufferInfo info(buffers.at(number(b[@"slot"])), 0, number(b[@"bytes"]));
            device->updateDescriptorSets(
                vk::WriteDescriptorSet(set, number(b[@"binding"]), 0, 1, storage, nullptr, &info), {});
        }
        cmd.bindPipeline(vk::PipelineBindPoint::eCompute, *r.pipeline);
        cmd.bindDescriptorSets(vk::PipelineBindPoint::eCompute, *r.pipelineLayout, 0, set, {});
        NSArray *grid = stage[@"dispatch"];
        cmd.dispatch(number(grid[0]), number(grid[1]), number(grid[2]));
        vk::MemoryBarrier barrier(vk::AccessFlagBits::eShaderWrite, vk::AccessFlagBits::eShaderRead |
                                                                        vk::AccessFlagBits::eShaderWrite |
                                                                        vk::AccessFlagBits::eHostRead);
        cmd.pipelineBarrier(stageFlag, stageFlag | vk::PipelineStageFlagBits::eHost, {}, barrier, {}, {});
    }
    cmd.end();
    host.queue.submit(vk::SubmitInfo({}, {}, cmd), {});
    host.queue.waitIdle();
    Floats result(p.elements);
    auto mem = memory.at(p.output);
    memcpy(result.data(), device->mapMemory(mem, 0, p.elements * 4), p.elements * 4);
    device->unmapMemory(mem);
    return result;
}
#endif
