using Images = std::array<VkImageView, inputs.size()>;
inline void update(VkDevice device, VkDescriptorSet set, const Images& images) {
    for (std::size_t i = 0; i < inputs.size(); ++i)
        image_descriptor(device, set, inputs[i].binding, images[i]);
}
inline void encode(VkCommandBuffer cmd, const Pipeline& pipeline) {
    bind(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
    vkCmdDraw(cmd, 3, 1, 0, 0);
}
