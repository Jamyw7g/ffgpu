// Single-device, single-queue setup. Enable portability extensions only where advertised.
#pragma once
#include <algorithm>
#include <cstring>
#include <stdexcept>
#include <utility>
#include <vector>
#include <vulkan/vulkan.hpp>

struct VulkanDevice {
    vk::UniqueInstance instance;
    vk::PhysicalDevice physical;
    vk::UniqueDevice device;
    vk::Queue queue;
    vk::UniqueCommandPool commandPool;
    std::vector<vk::UniqueDeviceMemory> memory;
    std::vector<vk::UniqueBuffer> buffers;
    std::vector<vk::UniqueImage> images;
    std::vector<vk::UniqueImageView> views;

    explicit VulkanDevice(vk::QueueFlagBits capability = vk::QueueFlagBits::eGraphics) {
        auto hasExtension = [](const auto &list, const char *name) {
            for (const auto &ext : list)
                if (!strcmp(ext.extensionName, name))
                    return true;
            return false;
        };
        vk::ApplicationInfo app("ffgpu-native", 1, nullptr, 0, VK_API_VERSION_1_1);
        const char *ext = "VK_KHR_portability_enumeration";
        vk::InstanceCreateInfo info({}, &app);
        if (hasExtension(vk::enumerateInstanceExtensionProperties(), ext)) {
            info.flags = vk::InstanceCreateFlagBits::eEnumeratePortabilityKHR;
            info.enabledExtensionCount = 1;
            info.ppEnabledExtensionNames = &ext;
        }
        instance = vk::createInstanceUnique(info);
        for (auto gpu : instance->enumeratePhysicalDevices()) {
            if (gpu.getProperties().apiVersion < VK_API_VERSION_1_1)
                continue;
            auto families = gpu.getQueueFamilyProperties();
            for (unsigned i = 0; i < families.size(); ++i) {
                if (!(families[i].queueFlags & capability))
                    continue;
                physical = gpu;
                float priority = 1;
                vk::DeviceQueueCreateInfo queueInfo({}, i, 1, &priority);
                vk::DeviceCreateInfo desc({}, 1, &queueInfo);
                const char *subset = "VK_KHR_portability_subset";
                if (hasExtension(gpu.enumerateDeviceExtensionProperties(), subset)) {
                    desc.enabledExtensionCount = 1;
                    desc.ppEnabledExtensionNames = &subset;
                }
                device = physical.createDeviceUnique(desc);
                queue = device->getQueue(i, 0);
                commandPool = device->createCommandPoolUnique({{}, i});
                return;
            }
        }
        throw std::runtime_error("No compatible Vulkan 1.1 queue");
    }

    vk::DeviceMemory allocate(vk::MemoryRequirements req, vk::MemoryPropertyFlags flags) {
        auto props = physical.getMemoryProperties();
        for (unsigned i = 0; i < props.memoryTypeCount; ++i) {
            if ((req.memoryTypeBits & (1u << i)) && (props.memoryTypes[i].propertyFlags & flags) == flags) {
                memory.push_back(device->allocateMemoryUnique({req.size, i}));
                return *memory.back();
            }
        }
        throw std::runtime_error("No matching Vulkan memory type");
    }

    auto buffer(unsigned bytes, vk::BufferUsageFlags usage) {
        using Memory = vk::MemoryPropertyFlagBits;
        buffers.push_back(device->createBufferUnique({{}, bytes, usage}));
        auto buf = *buffers.back();
        auto mem =
            allocate(device->getBufferMemoryRequirements(buf), Memory::eHostVisible | Memory::eHostCoherent);
        device->bindBufferMemory(buf, mem, 0);
        return std::pair{buf, mem};
    }

    auto image(vk::Extent3D extent, vk::ImageUsageFlags usage, bool depth = false) {
        const auto limits = physical.getProperties().limits;
        if (std::max(extent.width, extent.height) > limits.maxImageDimension2D ||
            extent.width > limits.maxFramebufferWidth || extent.height > limits.maxFramebufferHeight)
            throw std::runtime_error("Image dimensions exceed Vulkan device limits");
        auto format = depth ? vk::Format::eD32Sfloat : vk::Format::eR8G8B8A8Unorm;
        vk::ImageSubresourceRange sub(depth ? vk::ImageAspectFlagBits::eDepth : vk::ImageAspectFlagBits::eColor,
                                      0, 1, 0, 1);
        images.push_back(device->createImageUnique({{},
                                                    vk::ImageType::e2D,
                                                    format,
                                                    extent,
                                                    1,
                                                    1,
                                                    vk::SampleCountFlagBits::e1,
                                                    vk::ImageTiling::eOptimal,
                                                    usage}));
        auto tex = *images.back();
        device->bindImageMemory(
            tex, allocate(device->getImageMemoryRequirements(tex), vk::MemoryPropertyFlagBits::eDeviceLocal),
            0);
        views.push_back(device->createImageViewUnique({{}, tex, vk::ImageViewType::e2D, format, {}, sub}));
        return std::pair{tex, *views.back()};
    }
};
