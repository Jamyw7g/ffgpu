// Native Vulkan 1.1, C++17. The generated shader and bindings are embedded.
#include "affine.vulkan.hpp"
#include "../native/vulkan_device.hpp"
#include <cstdio>

namespace op = ff_affine::vulkan;

int main() try {
    VulkanDevice host(vk::QueueFlagBits::eCompute);
    auto &device = host.device;
    op::Buffers buffers{};
    std::array<vk::DeviceMemory, op::slot_bytes.size()> memory{};
    for (std::size_t i = 0; i < buffers.size(); ++i) {
        auto [buffer, mem] =
            host.buffer(static_cast<unsigned>(op::slot_bytes[i]), vk::BufferUsageFlagBits::eStorageBuffer);
        buffers[i] = buffer;
        memory[i] = mem;
    }
    const float x[] = {-3, -1, 0, 2, 5};
    static_assert(op::inputs[0].count == 5 && op::output_bytes == sizeof(x));
    auto input = memory[op::inputs[0].slot];
    std::memcpy(device->mapMemory(input, 0, sizeof(x)), x, sizeof(x));
    device->unmapMemory(input);

    struct Resources {
        vk::UniqueDescriptorSetLayout descriptors;
        vk::UniquePipelineLayout layout;
        vk::UniquePipeline pipeline;
        vk::UniqueDescriptorPool pool;
    };
    std::array<Resources, op::kernels.size()> resources{};
    op::Pipelines pipelines{};
    constexpr auto type = vk::DescriptorType::eStorageBuffer;
    constexpr auto compute = vk::ShaderStageFlagBits::eCompute;
    for (std::size_t i = 0; i < op::kernels.size(); ++i) {
        auto &r = resources[i];
        const auto &k = op::kernels[i];
        std::vector<vk::DescriptorSetLayoutBinding> desc;
        for (std::size_t j = 0; j < k.binding_count; ++j)
            desc.emplace_back(k.bindings[j].index, type, 1, compute);
        r.descriptors = device->createDescriptorSetLayoutUnique({{}, desc});
        r.layout = device->createPipelineLayoutUnique({{}, 1, &*r.descriptors});
        auto module = device->createShaderModuleUnique(
            {{}, k.shader.bytes, static_cast<const std::uint32_t *>(k.shader.code)});
        vk::PipelineShaderStageCreateInfo cs({}, compute, *module, k.shader.entry);
        r.pipeline = device->createComputePipelineUnique({}, {{}, cs, *r.layout}).value;
        vk::DescriptorPoolSize count(type, static_cast<unsigned>(desc.size()));
        r.pool = device->createDescriptorPoolUnique({{}, 1, 1, &count});
        auto set = device->allocateDescriptorSets({*r.pool, 1, &*r.descriptors})[0];
        pipelines[i] = {*r.pipeline, *r.layout, set};
    }
    op::update(*device, pipelines, buffers);
    auto cmds = device->allocateCommandBuffersUnique({*host.commandPool, vk::CommandBufferLevel::ePrimary, 1});
    auto cmd = *cmds.front();
    cmd.begin(vk::CommandBufferBeginInfo{});
    op::encode(cmd, pipelines);
    vk::MemoryBarrier barrier(vk::AccessFlagBits::eShaderWrite, vk::AccessFlagBits::eHostRead);
    cmd.pipelineBarrier(vk::PipelineStageFlagBits::eComputeShader, vk::PipelineStageFlagBits::eHost, {},
                        barrier, {}, {});
    cmd.end();
    host.queue.submit(vk::SubmitInfo({}, {}, cmd), {});
    host.queue.waitIdle();

    auto output = memory[op::output_slot];
    auto y = static_cast<const float *>(device->mapMemory(output, 0, op::output_bytes));
    for (std::size_t i = 0; i < op::output_bytes / sizeof(float); ++i)
        std::printf("%g%c", y[i], i + 1 == op::output_bytes / sizeof(float) ? '\n' : ' ');
    device->unmapMemory(output);
    return 0;
} catch (const std::exception &e) {
    std::fprintf(stderr, "%s\n", e.what());
    return 1;
}
