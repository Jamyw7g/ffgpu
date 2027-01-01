using Pipelines = std::array<Pipeline, kernels.size()>;
using Buffers = std::array<VkBuffer, slot_bytes.size()>;

// Call once per set of resources. Each kernel has a separate descriptor set.
inline void update(VkDevice device, const Pipelines& pipelines, const Buffers& buffers) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        for (std::size_t j = 0; j < kernels[i].binding_count; ++j) {
            const auto& b = kernels[i].bindings[j];
            buffer_descriptor(device, pipelines[i].set, b.index, buffers[b.slot], b.bytes,
                              VK_DESCRIPTOR_TYPE_STORAGE_BUFFER);
        }
    }
}
// The host supplies visibility from prior work and into the next consumer.
inline void encode(VkCommandBuffer cmd, const Pipelines& pipelines) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        if (i) {
            VkMemoryBarrier barrier{};
            barrier.sType = VK_STRUCTURE_TYPE_MEMORY_BARRIER;
            barrier.srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT;
            barrier.dstAccessMask = VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_SHADER_READ_BIT;
            vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
                                 0, 1, &barrier, 0, nullptr, 0, nullptr);
        }
        bind(cmd, VK_PIPELINE_BIND_POINT_COMPUTE, pipelines[i]);
        const auto& n = kernels[i].groups;
        vkCmdDispatch(cmd, n[0], n[1], n[2]);
    }
}
