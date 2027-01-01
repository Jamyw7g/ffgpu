using Images = std::array<VkImageView, textures.size()>;
inline void update_draw(VkDevice device, VkDescriptorSet set, const Draw& draw, VkBuffer uniforms,
                        const Images& images) {
    buffer_descriptor(device, set, 0, uniforms, uniform_bytes, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER);
    for (std::size_t i = 0; i < draw.textures.size(); ++i) {
        const auto index = draw.textures[i];
        if (index >= 0) image_descriptor(device, set, static_cast<unsigned>(i+1), images[index]);
    }
}
inline void encode_draw(VkCommandBuffer cmd, const Draw& draw, const Pipeline& pipeline,
                        VkBuffer vertices, VkBuffer indices) {
    bind(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
    const VkDeviceSize offset = 0;
    vkCmdBindVertexBuffers(cmd, 0, 1, &vertices, &offset);
    vkCmdBindIndexBuffer(cmd, indices, 0, VK_INDEX_TYPE_UINT32);
    vkCmdDrawIndexed(cmd, meshes[draw.mesh].index_count, 1, 0, 0, 0);
}
inline void update_resolve(VkDevice device, VkDescriptorSet set, VkImageView color, VkImageView depth) {
    image_descriptor(device, set, 0, color);
    image_descriptor(device, set, 1, depth);
}
// Call inside the output render pass after making the raster attachments shader-readable.
inline void encode_resolve(VkCommandBuffer cmd, const Pipeline& pipeline) {
    bind(cmd, VK_PIPELINE_BIND_POINT_GRAPHICS, pipeline);
    vkCmdDraw(cmd, 3, 1, 0, 0);
}
