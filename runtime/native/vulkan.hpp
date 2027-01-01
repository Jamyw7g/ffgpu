// The application owns the device, pipeline, layout, descriptor set and command buffer.
struct Pipeline {
    VkPipeline handle;
    VkPipelineLayout layout;
    VkDescriptorSet set;
};
inline VkResult make_module(VkDevice device, const Shader& shader, VkShaderModule* module) {
    VkShaderModuleCreateInfo info{};
    info.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO;
    info.codeSize = shader.bytes;
    info.pCode = static_cast<const std::uint32_t*>(shader.code);
    return vkCreateShaderModule(device, &info, nullptr, module);
}
inline void bind(VkCommandBuffer cmd, VkPipelineBindPoint point, const Pipeline& p) {
    vkCmdBindPipeline(cmd, point, p.handle);
    if (p.set) vkCmdBindDescriptorSets(cmd, point, p.layout, 0, 1, &p.set, 0, nullptr);
}
inline void buffer_descriptor(VkDevice device, VkDescriptorSet set, unsigned index, VkBuffer buffer,
                              VkDeviceSize bytes, VkDescriptorType type) {
    VkDescriptorBufferInfo info{buffer, 0, bytes};
    VkWriteDescriptorSet write{};
    write.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET;
    write.dstSet = set;
    write.dstBinding = index;
    write.descriptorCount = 1;
    write.descriptorType = type;
    write.pBufferInfo = &info;
    vkUpdateDescriptorSets(device, 1, &write, 0, nullptr);
}
inline void image_descriptor(VkDevice device, VkDescriptorSet set, unsigned index, VkImageView image,
                             VkImageLayout layout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL) {
    VkDescriptorImageInfo info{VK_NULL_HANDLE, image, layout};
    VkWriteDescriptorSet write{};
    write.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET;
    write.dstSet = set;
    write.dstBinding = index;
    write.descriptorCount = 1;
    write.descriptorType = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE;
    write.pImageInfo = &info;
    vkUpdateDescriptorSets(device, 1, &write, 0, nullptr);
}
