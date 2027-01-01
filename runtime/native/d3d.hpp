// A non-binary shader contains HLSL 2018 source. Use --dxc dxc for embedded DXIL.
inline D3D12_SHADER_BYTECODE bytecode(const Shader& shader) {
    return shader.binary ? D3D12_SHADER_BYTECODE{shader.code, shader.bytes} : D3D12_SHADER_BYTECODE{};
}
struct Pipeline {
    ID3D12PipelineState* state;
    ID3D12RootSignature* root;
};
