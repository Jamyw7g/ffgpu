using Pipelines = std::array<id<MTLComputePipelineState>, kernels.size()>;
using Buffers = std::array<id<MTLBuffer>, slot_bytes.size()>;

inline bool make_pipelines(id<MTLDevice> device, Pipelines& pipelines, NSError** error) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        auto fn = make_function(device, kernels[i].shader, error);
        if (!fn) return false;
        pipelines[i] = [device newComputePipelineStateWithFunction:fn error:error];
        if (!pipelines[i]) return false;
    }
    return true;
}

// Supply a serial encoder and tracked buffers. The caller ends and submits it.
inline void encode(id<MTLComputeCommandEncoder> encoder, const Pipelines& pipelines, const Buffers& buffers) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        const auto& k = kernels[i];
        [encoder setComputePipelineState:pipelines[i]];
        for (std::size_t j = 0; j < k.binding_count; ++j) {
            const auto& b = k.bindings[j];
            [encoder setBuffer:buffers[b.slot] offset:0 atIndex:b.index];
        }
        for (std::size_t j = 0; j < k.shared_count; ++j)
            [encoder setThreadgroupMemoryLength:k.shared_bytes[j] atIndex:j];
        [encoder dispatchThreadgroups:MTLSizeMake(k.groups[0], k.groups[1], k.groups[2])
                 threadsPerThreadgroup:MTLSizeMake(k.workgroup[0], k.workgroup[1], k.workgroup[2])];
    }
}
