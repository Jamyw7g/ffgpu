// Independent indexed scene host for the exported SPIR-V and texture payloads.
// Texture loads require VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, no sampler object.
#pragma once
#include "vulkan.hpp"

static inline Frame vulkanScene(const ScenePackage &f) {
    using Layout = vk::ImageLayout;
    using Access = vk::AccessFlagBits;
    using Stage = vk::PipelineStageFlagBits;
    using Usage = vk::ImageUsageFlagBits;
    constexpr auto format = vk::Format::eR8G8B8A8Unorm;
    constexpr auto sampled = vk::DescriptorType::eSampledImage;
    constexpr auto color = vk::ImageAspectFlagBits::eColor;
    const vk::Extent2D size(f.rasterWidth, f.rasterHeight);

    VulkanHost host;
    auto &device = host.device;
    auto &queue = host.queue;
    auto &commandPool = host.commandPool;
    auto cmds = device->allocateCommandBuffersUnique({*commandPool, vk::CommandBufferLevel::ePrimary, 1});
    auto cmd = *cmds.front();

    cmd.begin(vk::CommandBufferBeginInfo{});
    std::vector<vk::DescriptorImageInfo> infos;
    for (Dict input in f.textures) {
        infos.push_back(host.sampledImage(cmd, input, f.assets[input[@"file"]]));
    }

    const vk::Extent3D extent(f.width, f.height, 1);
    const auto zFormat = vk::Format::eD32Sfloat;
    const auto zLayout = Layout::eDepthStencilAttachmentOptimal;
    const auto colorLayout = Layout::eColorAttachmentOptimal;
    const vk::Extent3D rasterSize(f.rasterWidth, f.rasterHeight, 1);
    const auto readUsage = f.supersampled() ? Usage::eSampled : Usage::eTransferSrc;
    auto [target, colorView] = host.image(rasterSize, Usage::eColorAttachment | readUsage);
    auto [depth, zView] = host.image(rasterSize, Usage::eDepthStencilAttachment | readUsage, true);
    auto desc = [](vk::Format fmt, vk::ImageLayout layout) {
        return vk::AttachmentDescription({}, fmt, vk::SampleCountFlagBits::e1, vk::AttachmentLoadOp::eClear,
                                         vk::AttachmentStoreOp::eStore, vk::AttachmentLoadOp::eDontCare,
                                         vk::AttachmentStoreOp::eDontCare, Layout::eUndefined, layout);
    };
    std::array attachments = {desc(format, colorLayout), desc(zFormat, zLayout)};
    vk::AttachmentReference colorRef(0, colorLayout), depthRef(1, zLayout);
    vk::SubpassDescription subpass({}, vk::PipelineBindPoint::eGraphics, 0, nullptr, 1, &colorRef, nullptr,
                                   &depthRef);
    auto pass = device->createRenderPassUnique({{}, 2, attachments.data(), 1, &subpass});
    std::array fbViews = {colorView, zView};
    auto fb = device->createFramebufferUnique({{}, *pass, 2, fbViews.data(), size.width, size.height, 1});
    vk::Rect2D rect({}, size);
    vk::Viewport viewport(0, 0, (float)size.width, (float)size.height, 0, 1);
    vk::PipelineViewportStateCreateInfo viewportState({}, 1, &viewport, 1, &rect);
    vk::PipelineRasterizationStateCreateInfo raster;
    raster.lineWidth = 1;
    vk::PipelineMultisampleStateCreateInfo msaa;
    vk::PipelineInputAssemblyStateCreateInfo assembly({}, vk::PrimitiveTopology::eTriangleList);
    const auto v2 = vk::Format::eR32G32Sfloat, v3 = vk::Format::eR32G32B32Sfloat,
               v4 = vk::Format::eR32G32B32A32Sfloat;
    const vk::VertexInputAttributeDescription attrs[] = {
        {0, 0, v3, 0}, {1, 0, v3, 12}, {2, 0, v2, 24}, {3, 0, v4, 32}, {4, 0, v4, 48}};
    vk::VertexInputBindingDescription binding(0, 64, vk::VertexInputRate::eVertex);
    vk::PipelineVertexInputStateCreateInfo vertex({}, 1, &binding, 5, attrs);

    const auto uniform = vk::DescriptorType::eUniformBuffer;
    auto vert = vk::ShaderStageFlagBits::eVertex, frag = vk::ShaderStageFlagBits::eFragment;
    unsigned drawCount = (unsigned)f.draws.count + unsigned(f.supersampled());
    std::array sizes = {vk::DescriptorPoolSize(uniform, drawCount),
                        vk::DescriptorPoolSize(sampled, 5 * drawCount)};
    auto pool = device->createDescriptorPoolUnique({{}, drawCount, 2, sizes.data()});
    std::vector<vk::UniqueDescriptorSetLayout> layouts;
    std::vector<vk::UniquePipelineLayout> pipelineLayouts;
    std::vector<vk::UniquePipeline> pipelines;
    std::array<vk::ClearValue, 2> clears = {vk::ClearColorValue(f.clear), vk::ClearDepthStencilValue(1.f, 0)};
    cmd.beginRenderPass({*pass, *fb, rect, 2, clears.data()}, vk::SubpassContents::eInline);
    std::map<std::string, vk::Buffer> uploaded;
    auto upload = [&](NSString *path, vk::BufferUsageFlags usage) {
        if (uploaded.contains(path.UTF8String))
            return uploaded.at(path.UTF8String);
        NSData *data = f.assets[path];
        auto [buf, mem] = host.buffer((unsigned)data.length, usage);
        memcpy(device->mapMemory(mem, 0, data.length), data.bytes, data.length);
        device->unmapMemory(mem);
        return uploaded[path.UTF8String] = buf;
    };
    // Both passes use RGBA8/D32. A null draw selects the fullscreen resolve.
    auto makePipeline = [&](Dict d, const std::vector<vk::DescriptorSetLayoutBinding> &bindings) {
        auto layout = device->createDescriptorSetLayoutUnique({{}, bindings});
        auto pipelineLayout = device->createPipelineLayoutUnique({{}, 1, &*layout});
        std::vector<vk::UniqueShaderModule> modules;
        std::vector<vk::PipelineShaderStageCreateInfo> stages;
        for (unsigned i : {0, 1}) {
            Dict item = d ? f.code(d, i, @"vulkan") : f.resolveCode(i, @"vulkan");
            NSData *data = file(f.dir, item[@"file"]);
            modules.push_back(host.module(data));
            stages.emplace_back(vk::PipelineShaderStageCreateFlags{}, i ? frag : vert, *modules.back(),
                                [item[@"entry"] UTF8String]);
        }
        vk::PipelineDepthStencilStateCreateInfo z;
        z.depthTestEnable = !d || f.test;
        z.depthCompareOp = d ? vk::CompareOp::eLess : vk::CompareOp::eAlways;
        z.depthWriteEnable = !d || [d[@"depth_write"] boolValue];
        vk::PipelineColorBlendAttachmentState blend;
        blend.colorWriteMask = vk::ColorComponentFlagBits::eR | vk::ColorComponentFlagBits::eG |
                               vk::ColorComponentFlagBits::eB | vk::ColorComponentFlagBits::eA;
        blend.blendEnable = d && [d[@"blend"] boolValue];
        blend.srcColorBlendFactor = vk::BlendFactor::eSrcAlpha;
        blend.srcAlphaBlendFactor = vk::BlendFactor::eOne;
        blend.dstColorBlendFactor = blend.dstAlphaBlendFactor = vk::BlendFactor::eOneMinusSrcAlpha;
        vk::PipelineColorBlendStateCreateInfo blendState({}, false, vk::LogicOp::eCopy, 1, &blend);
        vk::PipelineVertexInputStateCreateInfo empty;
        vk::GraphicsPipelineCreateInfo graphics({}, 2, stages.data(), d ? &vertex : &empty, &assembly, nullptr,
                                                &viewportState, &raster, &msaa, &z, &blendState, nullptr,
                                                *pipelineLayout, *pass);
        auto pipeline = device->createGraphicsPipelineUnique({}, graphics).value;
        pipelines.push_back(std::move(pipeline));
        pipelineLayouts.push_back(std::move(pipelineLayout));
        layouts.push_back(std::move(layout));
    };
    std::map<unsigned, size_t> cache;
    for (Dict d in f.draws) {
        unsigned key = 4 * number(d[@"program"]) + 2 * [d[@"blend"] boolValue] + [d[@"depth_write"] boolValue];
        if (!cache.contains(key)) {
            std::vector<vk::DescriptorSetLayoutBinding> bindings = {{0, uniform, 1, vert | frag}};
            for (Dict tex in d[@"textures"])
                bindings.emplace_back(number(tex[@"binding"]), sampled, 1, frag);
            cache[key] = pipelines.size();
            makePipeline(d, bindings);
        }
        auto index = cache.at(key);
        auto &layout = layouts.at(index);
        auto &pipelineLayout = pipelineLayouts.at(index);
        auto set = device->allocateDescriptorSets({*pool, 1, &*layout})[0];
        auto ubo = upload(d[@"uniform"], vk::BufferUsageFlagBits::eUniformBuffer);
        vk::DescriptorBufferInfo u(ubo, 0, VK_WHOLE_SIZE);
        device->updateDescriptorSets(vk::WriteDescriptorSet(set, 0, 0, 1, uniform, nullptr, &u), {});
        for (Dict tex in d[@"textures"]) {
            auto &info = infos.at(number(tex[@"texture"]));
            device->updateDescriptorSets(
                vk::WriteDescriptorSet(set, number(tex[@"binding"]), 0, 1, sampled, &info), {});
        }
        cmd.bindPipeline(vk::PipelineBindPoint::eGraphics, *pipelines.at(index));
        cmd.bindDescriptorSets(vk::PipelineBindPoint::eGraphics, *pipelineLayout, 0, set, {});
        Dict m = f.meshes[number(d[@"mesh"])];
        vk::DeviceSize zero = 0;
        auto vertices = upload(m[@"vertices"], vk::BufferUsageFlagBits::eVertexBuffer);
        cmd.bindVertexBuffers(0, 1, &vertices, &zero);
        cmd.bindIndexBuffer(upload(m[@"indices"], vk::BufferUsageFlagBits::eIndexBuffer), 0,
                            vk::IndexType::eUint32);
        cmd.drawIndexed(number(m[@"index_count"]), 1, 0, 0, 0);
    }
    cmd.endRenderPass();

    vk::UniqueFramebuffer finalFB;
    if (f.supersampled()) {
        // Both reads use texel loads and VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE.
        const auto readLayout = Layout::eShaderReadOnlyOptimal;
        auto readable = [&](vk::Image image, vk::ImageAspectFlagBits aspect, Layout layout, Access write) {
            vk::ImageSubresourceRange sub(aspect, 0, 1, 0, 1);
            vk::ImageMemoryBarrier barrier(write, Access::eShaderRead, layout, readLayout,
                                           VK_QUEUE_FAMILY_IGNORED, VK_QUEUE_FAMILY_IGNORED, image, sub);
            cmd.pipelineBarrier(Stage::eAllGraphics, Stage::eFragmentShader, {}, {}, {}, barrier);
        };
        readable(target, color, colorLayout, Access::eColorAttachmentWrite);
        readable(depth, vk::ImageAspectFlagBits::eDepth, zLayout, Access::eDepthStencilAttachmentWrite);
        rect.extent = vk::Extent2D(f.width, f.height);
        viewport.width = (float)f.width;
        viewport.height = (float)f.height;
        makePipeline(nil, {{0, sampled, 1, frag}, {1, sampled, 1, frag}});
        auto set = device->allocateDescriptorSets({*pool, 1, &*layouts.back()})[0];
        for (unsigned i : {0, 1}) {
            vk::DescriptorImageInfo info({}, fbViews[i], readLayout);
            device->updateDescriptorSets(vk::WriteDescriptorSet(set, i, 0, 1, sampled, &info), {});
        }
        std::tie(target, colorView) = host.image(extent, Usage::eColorAttachment | Usage::eTransferSrc);
        std::tie(depth, zView) = host.image(extent, Usage::eDepthStencilAttachment | Usage::eTransferSrc, true);
        std::array views = {colorView, zView};
        finalFB = device->createFramebufferUnique({{}, *pass, 2, views.data(), f.width, f.height, 1});
        cmd.beginRenderPass({*pass, *finalFB, rect, 2, clears.data()}, vk::SubpassContents::eInline);
        cmd.bindPipeline(vk::PipelineBindPoint::eGraphics, *pipelines.back());
        cmd.bindDescriptorSets(vk::PipelineBindPoint::eGraphics, *pipelineLayouts.back(), 0, set, {});
        cmd.draw(3, 1, 0, 0);
        cmd.endRenderPass();
    }
    unsigned len = f.width * f.height * 4;
    auto copy = [&](vk::Image image, vk::ImageAspectFlagBits aspect, Layout layout, Access access) {
        vk::ImageSubresourceRange sub(aspect, 0, 1, 0, 1);
        vk::ImageMemoryBarrier ready(access, Access::eTransferRead, layout, Layout::eTransferSrcOptimal,
                                     VK_QUEUE_FAMILY_IGNORED, VK_QUEUE_FAMILY_IGNORED, image, sub);
        cmd.pipelineBarrier(Stage::eAllGraphics, Stage::eTransfer, {}, {}, {}, ready);
        auto [dst, mem] = host.buffer(len, vk::BufferUsageFlagBits::eTransferDst);
        vk::ImageSubresourceLayers layers(aspect, 0, 0, 1);
        cmd.copyImageToBuffer(image, Layout::eTransferSrcOptimal, dst,
                              vk::BufferImageCopy(0, 0, 0, layers, {}, extent));
        return mem;
    };
    auto pixels = copy(target, color, colorLayout, Access::eColorAttachmentWrite);
    auto z = copy(depth, vk::ImageAspectFlagBits::eDepth, zLayout, Access::eDepthStencilAttachmentWrite);
    vk::MemoryBarrier read(Access::eTransferWrite, Access::eHostRead);
    cmd.pipelineBarrier(Stage::eTransfer, Stage::eHost, {}, read, {}, {});
    cmd.end();
    queue.submit(vk::SubmitInfo({}, {}, cmd), {});
    queue.waitIdle();
    Frame result{Bytes(len), std::vector<float>(len / 4)};
    memcpy(result.rgba.data(), device->mapMemory(pixels, 0, len), len);
    device->unmapMemory(pixels);
    memcpy(result.depth.data(), device->mapMemory(z, 0, len), len);
    device->unmapMemory(z);
    return result;
}
