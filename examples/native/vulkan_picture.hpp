// Independent MoltenVK host for the exported SPIR-V pair.
// Texture loads require VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, no sampler object.
#pragma once
#include "vulkan.hpp"

static inline Bytes vulkanPicture(const PicturePackage &f) {
    using Layout = vk::ImageLayout;
    using Access = vk::AccessFlagBits;
    using Stage = vk::PipelineStageFlagBits;
    using Usage = vk::ImageUsageFlagBits;
    constexpr auto format = vk::Format::eR8G8B8A8Unorm;
    constexpr auto sampled = vk::DescriptorType::eSampledImage;
    constexpr auto color = vk::ImageAspectFlagBits::eColor;
    const vk::ImageSubresourceRange range(color, 0, 1, 0, 1);
    const vk::ImageSubresourceLayers layer(color, 0, 0, 1);
    const vk::Extent2D size(f.width, f.height);

    VulkanHost host;
    auto &device = host.device;
    auto &queue = host.queue;
    auto &commandPool = host.commandPool;
    auto cmds = device->allocateCommandBuffersUnique({*commandPool, vk::CommandBufferLevel::ePrimary, 1});
    auto cmd = *cmds.front();

    cmd.begin(vk::CommandBufferBeginInfo{});
    std::vector<vk::DescriptorSetLayoutBinding> bindings;
    std::vector<vk::DescriptorImageInfo> infos;
    for (Dict input in f.images) {
        bindings.emplace_back(f.binding((unsigned)infos.size()), sampled, 1,
                              vk::ShaderStageFlagBits::eFragment);
        infos.push_back(host.sampledImage(cmd, input, input[@"rgba"]));
    }
    auto layout = device->createDescriptorSetLayoutUnique({{}, bindings});
    auto pipelineLayout = device->createPipelineLayoutUnique({{}, 1, &*layout});
    vk::UniqueDescriptorPool pool;
    if (!infos.empty()) {
        vk::DescriptorPoolSize count(sampled, (unsigned)infos.size());
        pool = device->createDescriptorPoolUnique({{}, 1, 1, &count});
        auto set = device->allocateDescriptorSets({*pool, 1, &*layout})[0];
        for (unsigned i = 0; i < infos.size(); ++i)
            device->updateDescriptorSets(vk::WriteDescriptorSet(set, f.binding(i), 0, 1, sampled, &infos[i]),
                                         {});
        cmd.bindDescriptorSets(vk::PipelineBindPoint::eGraphics, *pipelineLayout, 0, set, {});
    }

    const vk::Extent3D extent(f.width, f.height, 1);
    auto [target, colorView] = host.image(extent, Usage::eColorAttachment | Usage::eTransferSrc);
    vk::AttachmentDescription attachment({}, format, vk::SampleCountFlagBits::e1,
                                         vk::AttachmentLoadOp::eDontCare, vk::AttachmentStoreOp::eStore,
                                         vk::AttachmentLoadOp::eDontCare, vk::AttachmentStoreOp::eDontCare,
                                         Layout::eUndefined, Layout::eColorAttachmentOptimal);
    vk::AttachmentReference ref(0, Layout::eColorAttachmentOptimal);
    vk::SubpassDescription subpass({}, vk::PipelineBindPoint::eGraphics, 0, nullptr, 1, &ref);
    auto pass = device->createRenderPassUnique({{}, 1, &attachment, 1, &subpass});
    auto fb = device->createFramebufferUnique({{}, *pass, 1, &colorView, f.width, f.height, 1});
    std::vector<vk::UniqueShaderModule> modules;
    std::vector<vk::PipelineShaderStageCreateInfo> stages;
    for (unsigned i : {0, 1}) {
        Dict item = f.code(i, @"vulkan");
        NSData *data = file(f.dir, item[@"file"]);
        modules.push_back(host.module(data));
        auto stage = i ? vk::ShaderStageFlagBits::eFragment : vk::ShaderStageFlagBits::eVertex;
        stages.emplace_back(vk::PipelineShaderStageCreateFlags{}, stage, *modules.back(),
                            [item[@"entry"] UTF8String]);
    }
    vk::PipelineVertexInputStateCreateInfo vertex;
    vk::PipelineInputAssemblyStateCreateInfo assembly({}, vk::PrimitiveTopology::eTriangleList);
    vk::Viewport viewport(0, 0, (float)f.width, (float)f.height, 0, 1);
    vk::Rect2D rect({}, size);
    vk::PipelineViewportStateCreateInfo viewportState({}, 1, &viewport, 1, &rect);
    vk::PipelineRasterizationStateCreateInfo raster;
    raster.lineWidth = 1;
    vk::PipelineMultisampleStateCreateInfo msaa;
    vk::PipelineColorBlendAttachmentState blend;
    blend.colorWriteMask = vk::ColorComponentFlagBits::eR | vk::ColorComponentFlagBits::eG |
                           vk::ColorComponentFlagBits::eB | vk::ColorComponentFlagBits::eA;
    vk::PipelineColorBlendStateCreateInfo blendState({}, false, vk::LogicOp::eCopy, 1, &blend);
    vk::GraphicsPipelineCreateInfo desc({}, (unsigned)stages.size(), stages.data(), &vertex, &assembly, nullptr,
                                        &viewportState, &raster, &msaa, nullptr, &blendState, nullptr,
                                        *pipelineLayout, *pass);
    auto pipeline = device->createGraphicsPipelineUnique({}, desc).value;
    cmd.beginRenderPass({*pass, *fb, rect}, vk::SubpassContents::eInline);
    cmd.bindPipeline(vk::PipelineBindPoint::eGraphics, *pipeline);
    cmd.draw(3, 1, 0, 0);
    cmd.endRenderPass();

    vk::ImageMemoryBarrier ready(Access::eColorAttachmentWrite, Access::eTransferRead,
                                 Layout::eColorAttachmentOptimal, Layout::eTransferSrcOptimal,
                                 VK_QUEUE_FAMILY_IGNORED, VK_QUEUE_FAMILY_IGNORED, target, range);
    cmd.pipelineBarrier(Stage::eColorAttachmentOutput, Stage::eTransfer, {}, {}, {}, ready);
    unsigned len = f.width * f.height * 4;
    auto [dst, mem] = host.buffer(len, vk::BufferUsageFlagBits::eTransferDst);
    cmd.copyImageToBuffer(target, Layout::eTransferSrcOptimal, dst,
                          vk::BufferImageCopy(0, 0, 0, layer, {}, extent));
    vk::MemoryBarrier read(Access::eTransferWrite, Access::eHostRead);
    cmd.pipelineBarrier(Stage::eTransfer, Stage::eHost, {}, read, {}, {});
    cmd.end();
    queue.submit(vk::SubmitInfo({}, {}, cmd), {});
    queue.waitIdle();
    Bytes result(len);
    memcpy(result.data(), device->mapMemory(mem, 0, len), len);
    device->unmapMemory(mem);
    return result;
}
