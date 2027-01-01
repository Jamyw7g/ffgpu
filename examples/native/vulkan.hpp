// macOS adapters for the native Vulkan device and the on-disk package format.
#pragma once
#include "package.hpp"
#include "vulkan_device.hpp"
#include <map>

struct VulkanHost : VulkanDevice {
    using VulkanDevice::VulkanDevice;

    vk::UniqueShaderModule module(NSData *data) {
        if (!data.length || (data.length % 4))
            throw std::runtime_error("Invalid SPIR-V byte count");
        return device->createShaderModuleUnique({{}, data.length, (const uint32_t *)data.bytes});
    }

    // Use a sampled-image descriptor without a separate sampler (textureLoad).
    vk::DescriptorImageInfo sampledImage(vk::CommandBuffer cmd, Dict input, NSData *data) {
        using Stage = vk::PipelineStageFlagBits;
        using Access = vk::AccessFlagBits;
        using Usage = vk::ImageUsageFlagBits;
        using Layout = vk::ImageLayout;
        const auto color = vk::ImageAspectFlagBits::eColor;
        const vk::ImageSubresourceRange range(color, 0, 1, 0, 1);
        const vk::ImageSubresourceLayers layer(color, 0, 0, 1);
        vk::Extent3D extent(number(input[@"width"]), number(input[@"height"]), 1);
        auto [tex, view] = image(extent, Usage::eTransferDst | Usage::eSampled);
        auto [src, mem] = buffer((unsigned)data.length, vk::BufferUsageFlagBits::eTransferSrc);
        memcpy(device->mapMemory(mem, 0, data.length), data.bytes, data.length);
        device->unmapMemory(mem);
        vk::ImageMemoryBarrier begin({}, Access::eTransferWrite, Layout::eUndefined,
                                     Layout::eTransferDstOptimal, VK_QUEUE_FAMILY_IGNORED,
                                     VK_QUEUE_FAMILY_IGNORED, tex, range);
        cmd.pipelineBarrier(Stage::eTopOfPipe, Stage::eTransfer, {}, {}, {}, begin);
        cmd.copyBufferToImage(src, tex, Layout::eTransferDstOptimal,
                              vk::BufferImageCopy(0, 0, 0, layer, {}, extent));
        vk::ImageMemoryBarrier end(Access::eTransferWrite, Access::eShaderRead, Layout::eTransferDstOptimal,
                                   Layout::eShaderReadOnlyOptimal, VK_QUEUE_FAMILY_IGNORED,
                                   VK_QUEUE_FAMILY_IGNORED, tex, range);
        cmd.pipelineBarrier(Stage::eTransfer, Stage::eFragmentShader, {}, {}, {}, end);
        return {nullptr, view, Layout::eShaderReadOnlyOptimal};
    }
};
