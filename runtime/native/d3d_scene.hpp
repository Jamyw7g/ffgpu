// Use b0 as a root CBV at parameter 0. Parameter 1 is an SRV table
// covering t0 through t5. Scene material textures occupy t1 through t5.
inline void encode_draw(ID3D12GraphicsCommandList* list, const Draw& draw, const Pipeline& p,
                        const D3D12_VERTEX_BUFFER_VIEW& vertices, const D3D12_INDEX_BUFFER_VIEW& indices,
                        D3D12_GPU_VIRTUAL_ADDRESS uniforms, D3D12_GPU_DESCRIPTOR_HANDLE images) {
    list->SetGraphicsRootSignature(p.root);
    list->SetPipelineState(p.state);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    list->SetGraphicsRootConstantBufferView(0, uniforms);
    list->SetGraphicsRootDescriptorTable(1, images);
    list->IASetVertexBuffers(0, 1, &vertices);
    list->IASetIndexBuffer(&indices);
    list->DrawIndexedInstanced(meshes[draw.mesh].index_count, 1, 0, 0, 0);
}
// The host transitions both raster textures and binds the output attachments.
// Bind raster color at t0 and raster depth at t1 in the same table layout.
inline void encode_resolve(ID3D12GraphicsCommandList* list, const Pipeline& p,
                           D3D12_GPU_DESCRIPTOR_HANDLE images) {
    list->SetGraphicsRootSignature(p.root);
    list->SetPipelineState(p.state);
    list->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    list->SetGraphicsRootDescriptorTable(1, images);
    list->DrawInstanced(3, 1, 0, 0);
}
