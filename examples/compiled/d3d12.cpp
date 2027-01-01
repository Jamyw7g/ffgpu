// Build affine.ff with -t d3d --dxc dxc --cpp affine.
// The batch helper creates a device, owns the buffers and waits for a fence.
#include "../native/d3d12.hpp"
#include "affine.d3d.hpp"
#include <cstring>

namespace op = ff_affine::d3d;

int main(int argc, char **argv) try {
    static_assert(op::kernels[0].shader.binary, "Compile with --dxc dxc to include DXIL");
    D3DBatch batch({}, argc == 2 && std::string(argv[1]) == "--warp");
    op::Buffers buffers{};
    op::States states{};
    for (std::size_t i = 0; i < buffers.size(); ++i) {
        D3D12_RESOURCE_DESC desc{};
        desc.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
        desc.Width = op::slot_bytes[i];
        desc.Height = desc.DepthOrArraySize = desc.MipLevels = desc.SampleDesc.Count = 1;
        desc.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        states[i] = D3D12_RESOURCE_STATE_COPY_DEST;
        buffers[i] = batch.resource(D3D12_HEAP_TYPE_DEFAULT, desc, states[i]).Get();
    }
    const float x[] = {-3, -1, 0, 2, 5};
    static_assert(op::inputs[0].count == 5 && op::output_bytes == sizeof(x));
    Bytes input(sizeof(x));
    std::memcpy(input.data(), x, sizeof(x));
    batch.cmd->CopyBufferRegion(buffers[op::inputs[0].slot], 0, batch.upload(input).Get(), 0, sizeof(x));

    op::Pipelines programs{};
    std::array<ComPtr<ID3D12RootSignature>, op::kernels.size()> roots;
    std::array<ComPtr<ID3D12PipelineState>, op::kernels.size()> states_gpu;
    for (std::size_t i = 0; i < op::kernels.size(); ++i) {
        const auto &k = op::kernels[i];
        std::vector<D3D12_ROOT_PARAMETER> params;
        for (std::size_t j = 0; j < k.binding_count; ++j)
            params.push_back(op::root_parameter(k.bindings[j]));
        D3D12_ROOT_SIGNATURE_DESC desc{static_cast<UINT>(params.size()), params.data(), 0, nullptr,
                                       D3D12_ROOT_SIGNATURE_FLAG_NONE};
        ComPtr<ID3DBlob> signature;
        check(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &signature, nullptr));
        check(batch.gpu->CreateRootSignature(0, signature->GetBufferPointer(), signature->GetBufferSize(),
                                             IID_PPV_ARGS(&roots[i])));
        D3D12_COMPUTE_PIPELINE_STATE_DESC state{};
        state.pRootSignature = roots[i].Get();
        state.CS = op::bytecode(k.shader);
        check(batch.gpu->CreateComputePipelineState(&state, IID_PPV_ARGS(&states_gpu[i])));
        programs[i] = {states_gpu[i].Get(), roots[i].Get()};
    }

    op::encode(batch.cmd.Get(), programs, buffers, states);
    auto output = buffers[op::output_slot];
    batch.transition(output, states[op::output_slot], D3D12_RESOURCE_STATE_COPY_SOURCE);
    auto result = batch.buffer(op::output_bytes, true);
    batch.cmd->CopyBufferRegion(result.Get(), 0, output, 0, op::output_bytes);
    batch.submit();
    void *mapped = nullptr;
    check(result->Map(0, nullptr, &mapped));
    auto y = static_cast<const float *>(mapped);
    for (std::size_t i = 0; i < op::output_bytes / sizeof(float); ++i)
        std::cout << (i ? " " : "") << y[i];
    std::cout << "\n";
    D3D12_RANGE none{};
    result->Unmap(0, &none);
    return 0;
} catch (const std::exception &e) {
    std::cerr << e.what() << '\n';
    return 1;
}
