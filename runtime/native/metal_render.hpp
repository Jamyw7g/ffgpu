using Images = std::array<id<MTLTexture>, inputs.size()>;

inline id<MTLRenderPipelineState> make_pipeline(id<MTLDevice> device, NSError** error) {
    auto desc = [MTLRenderPipelineDescriptor new];
    desc.vertexFunction = make_function(device, picture.vertex, error);
    if (!desc.vertexFunction) return nil;
    desc.fragmentFunction = make_function(device, picture.fragment, error);
    if (!desc.fragmentFunction) return nil;
    desc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    return [device newRenderPipelineStateWithDescriptor:desc error:error];
}
inline void encode(id<MTLRenderCommandEncoder> encoder, id<MTLRenderPipelineState> pipeline,
                   const Images& images) {
    [encoder setRenderPipelineState:pipeline];
    for (std::size_t i = 0; i < inputs.size(); ++i)
        [encoder setFragmentTexture:images[i] atIndex:inputs[i].binding];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
}
