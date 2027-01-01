using Pipelines = std::array<Pipeline, kernels.size()>;
using Buffers = std::array<ID3D12Resource*, slot_bytes.size()>;
using States = std::array<D3D12_RESOURCE_STATES, slot_bytes.size()>;

// Serialize these parameters in binding order, one root descriptor per binding.
inline D3D12_ROOT_PARAMETER root_parameter(const Binding& b) {
    D3D12_ROOT_PARAMETER p{};
    p.ParameterType = b.writable ? D3D12_ROOT_PARAMETER_TYPE_UAV : D3D12_ROOT_PARAMETER_TYPE_SRV;
    p.Descriptor = {b.index, 0};
    p.ShaderVisibility = D3D12_SHADER_VISIBILITY_ALL;
    return p;
}
// The caller supplies and retains the current state of each resource.
inline void encode(ID3D12GraphicsCommandList* list, const Pipelines& pipelines,
                   const Buffers& buffers, States& states) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        const auto& k = kernels[i];
        list->SetComputeRootSignature(pipelines[i].root);
        list->SetPipelineState(pipelines[i].state);
        for (std::size_t j = 0; j < k.binding_count; ++j) {
            const auto& b = k.bindings[j];
            auto resource = buffers[b.slot];
            auto& before = states[b.slot];
            auto after = b.writable ? D3D12_RESOURCE_STATE_UNORDERED_ACCESS
                                    : D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
            D3D12_RESOURCE_BARRIER barrier{};
            if (before == after && b.writable) {
                barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
                barrier.UAV.pResource = resource;
                list->ResourceBarrier(1, &barrier);
            } else if ((before & after) != after) {
                barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
                barrier.Transition = {resource, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, before, after};
                list->ResourceBarrier(1, &barrier);
                before = after;
            }
            auto address = resource->GetGPUVirtualAddress();
            if (b.writable) list->SetComputeRootUnorderedAccessView(static_cast<UINT>(j), address);
            else list->SetComputeRootShaderResourceView(static_cast<UINT>(j), address);
        }
        list->Dispatch(k.groups[0], k.groups[1], k.groups[2]);
    }
}
