using Images = std::array<id<MTLTexture>, textures.size()>;

// Configure the scene pipeline with this descriptor and the per-draw blend state.
inline MTLVertexDescriptor* vertex_descriptor() {
    auto desc = [MTLVertexDescriptor vertexDescriptor];
    for (const auto& a : attributes) {
        auto slot = desc.attributes[a.location];
        slot.offset = a.offset;
        slot.bufferIndex = 1;
        slot.format = a.components == 2 ? MTLVertexFormatFloat2 :
                      a.components == 3 ? MTLVertexFormatFloat3 : MTLVertexFormatFloat4;
    }
    desc.layouts[1].stride = vertex_stride;
    desc.layouts[1].stepFunction = MTLVertexStepFunctionPerVertex;
    return desc;
}
inline id<MTLRenderPipelineState> make_pipeline(id<MTLDevice> device, const Pair& pair,
                                              bool blend, bool resolve, NSError** error) {
    auto desc = [MTLRenderPipelineDescriptor new];
    desc.vertexFunction = make_function(device, pair.vertex, error);
    if (!desc.vertexFunction) return nil;
    desc.fragmentFunction = make_function(device, pair.fragment, error);
    if (!desc.fragmentFunction) return nil;
    if (!resolve) desc.vertexDescriptor = vertex_descriptor();
    auto color = desc.colorAttachments[0];
    color.pixelFormat = MTLPixelFormatRGBA8Unorm;
    color.blendingEnabled = blend;
    color.sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
    color.sourceAlphaBlendFactor = MTLBlendFactorOne;
    color.destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    color.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    desc.depthAttachmentPixelFormat = MTLPixelFormatDepth32Float;
    return [device newRenderPipelineStateWithDescriptor:desc error:error];
}
inline id<MTLDepthStencilState> make_depth_state(id<MTLDevice> device, bool write, bool resolve = false) {
    auto d = [MTLDepthStencilDescriptor new];
    d.depthCompareFunction = depth_test && !resolve ? MTLCompareFunctionLess : MTLCompareFunctionAlways;
    d.depthWriteEnabled = write;
    return [device newDepthStencilStateWithDescriptor:d];
}
inline void encode_draw(id<MTLRenderCommandEncoder> encoder, const Draw& draw,
                        id<MTLRenderPipelineState> pipeline, id<MTLDepthStencilState> depth_state,
                        id<MTLBuffer> vertices, id<MTLBuffer> indices, id<MTLBuffer> uniforms,
                        const Images& images) {
    [encoder setRenderPipelineState:pipeline];
    [encoder setDepthStencilState:depth_state];
    [encoder setVertexBuffer:uniforms offset:0 atIndex:0];
    [encoder setFragmentBuffer:uniforms offset:0 atIndex:0];
    [encoder setVertexBuffer:vertices offset:0 atIndex:1];
    for (std::size_t i = 0; i < draw.textures.size(); ++i) {
        const auto index = draw.textures[i];
        if (index >= 0) [encoder setFragmentTexture:images[index] atIndex:i+1];
    }
    [encoder drawIndexedPrimitives:MTLPrimitiveTypeTriangle
                       indexCount:meshes[draw.mesh].index_count
                        indexType:MTLIndexTypeUInt32 indexBuffer:indices indexBufferOffset:0];
}

// For needs_resolve, begin a second pass at output size with depth compare Always and writes enabled.
inline void encode_resolve(id<MTLRenderCommandEncoder> encoder, id<MTLRenderPipelineState> pipeline,
                           id<MTLDepthStencilState> depth_state, id<MTLTexture> color, id<MTLTexture> depth) {
    [encoder setRenderPipelineState:pipeline];
    [encoder setDepthStencilState:depth_state];
    [encoder setFragmentTexture:color atIndex:0];
    [encoder setFragmentTexture:depth atIndex:1];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
}
