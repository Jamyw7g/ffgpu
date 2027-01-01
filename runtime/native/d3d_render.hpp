// Root parameter 0 is an SRV descriptor table starting at t0. Fill it by
// inputs[i].binding, which may differ from i for a single image2 input.
inline void encode(ID3D12GraphicsCommandList* list, const Pipeline& p,
                   D3D12_GPU_DESCRIPTOR_HANDLE images) {
    list->SetGraphicsRootSignature(p.root);
    list->SetPipelineState(p.state);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    if (!inputs.empty()) list->SetGraphicsRootDescriptorTable(0, images);
    list->DrawInstanced(3, 1, 0, 0);
}
