// Use the compiler's DXIL binding index directly. The host owns the queue,
// device buffers and synchronization. No libffgpu or graphics framework.
#pragma once
#include "d3d12.hpp"
#include <iomanip>
#include <cstring>
#include <limits>

using TensorInputs = std::map<std::string, std::vector<float>>;
struct TensorResult {
    std::vector<unsigned> shape;
    std::vector<float> values;
};

inline TensorResult dispatchCompute(D3DBatch &batch, std::istream &in, TensorInputs inputs) {
    unsigned slots, initial, stages, outSlot, outBytes, rank;
    if (!(in >> slots >> initial >> stages >> outSlot >> outBytes >> rank) || !slots || slots > 8192 ||
        initial > slots || stages > 8192 || outSlot >= slots || !outBytes || outBytes > (128u << 20) ||
        rank > 6)
        throw std::runtime_error("Invalid compute index");
    TensorResult result;
    unsigned count = 1;
    for (unsigned i = 0; i < rank; ++i) {
        unsigned d;
        if (!(in >> d) || !d || d > (128u << 20) / 4 / count)
            throw std::runtime_error("Invalid output shape");
        result.shape.push_back(d);
        count *= d;
    }
    if (count * 4 != outBytes)
        throw std::runtime_error("Output byte count mismatch");

    // Each physical slot may serve several non-overlapping tensor lifetimes.
    std::vector<Resource> buffers;
    std::vector<unsigned> capacities;
    std::vector<D3D12_RESOURCE_STATES> states(slots, D3D12_RESOURCE_STATE_COPY_DEST);
    std::vector<bool> initialized(slots);
    for (unsigned i = 0; i < slots; ++i) {
        unsigned size;
        if (!(in >> size) || !size || size % 4 || size > (128u << 20))
            throw std::runtime_error("Invalid buffer size");
        D3D12_RESOURCE_DESC d{};
        d.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
        d.Width = size;
        d.Height = d.DepthOrArraySize = d.MipLevels = d.SampleDesc.Count = 1;
        d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        d.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        buffers.push_back(batch.resource(D3D12_HEAP_TYPE_DEFAULT, d, states[i]));
        capacities.push_back(size);
    }
    auto &cmd = batch.cmd;
    for (unsigned j = 0; j < initial; ++j) {
        unsigned slot;
        std::string name;
        if (!(in >> slot >> name) || slot >= slots || initialized[slot])
            throw std::runtime_error("Invalid input slot");
        Bytes data(capacities[slot]);
        if (name == "-") {
            unsigned n;
            if (!(in >> n) || n != data.size() / 4)
                throw std::runtime_error("Invalid literal length");
            for (unsigned i = 0; i < n; ++i) {
                uint32_t bits;
                if (!(in >> bits))
                    throw std::runtime_error("Incomplete tensor literal");
                std::memcpy(data.data() + i * 4, &bits, 4);
            }
        } else {
            auto it = inputs.find(name);
            if (it == inputs.end() || it->second.size() != data.size() / 4)
                throw std::runtime_error("Supply --tensor " + name + " with " +
                                         std::to_string(data.size() / 4) + " values");
            std::memcpy(data.data(), it->second.data(), data.size());
            inputs.erase(it);
        }
        cmd->CopyBufferRegion(buffers[slot].Get(), 0, batch.upload(data).Get(), 0, data.size());
        initialized[slot] = true;
    }
    if (!inputs.empty())
        throw std::runtime_error("Unknown tensor input: " + inputs.begin()->first);

    auto prepare = [&](unsigned slot, D3D12_RESOURCE_STATES state) {
        if (states[slot] != state) {
            batch.transition(buffers[slot].Get(), states[slot], state);
            states[slot] = state;
        } else if (state == D3D12_RESOURCE_STATE_UNORDERED_ACCESS) {
            D3D12_RESOURCE_BARRIER barrier{};
            barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
            barrier.UAV.pResource = buffers[slot].Get();
            cmd->ResourceBarrier(1, &barrier);
        }
    };
    std::vector<ComPtr<ID3D12RootSignature>> roots(stages);
    std::vector<ComPtr<ID3D12PipelineState>> pipelines(stages);
    for (unsigned j = 0; j < stages; ++j) {
        std::string shader;
        unsigned x, y, z, n;
        if (!(in >> shader >> x >> y >> z >> n) || !x || !y || !z || x > 65535 || y > 65535 || z > 65535 ||
            !n || n > 8)
            throw std::runtime_error("Invalid workgroup count or binding count");
        // ByteAddressBuffer and RWByteAddressBuffer can use root SRVs and UAVs.
        std::vector<D3D12_ROOT_PARAMETER> params(n);
        std::vector<unsigned> ids(n);
        for (unsigned k = 0; k < n; ++k) {
            unsigned slot, binding, write;
            if (!(in >> slot >> binding >> write) || slot >= slots || binding != k || write != (k + 1 == n) ||
                (!write && !initialized[slot]))
                throw std::runtime_error("Invalid buffer binding");
            auto &p = params[k];
            p.ParameterType = write ? D3D12_ROOT_PARAMETER_TYPE_UAV : D3D12_ROOT_PARAMETER_TYPE_SRV;
            p.Descriptor = {binding, 0};
            p.ShaderVisibility = D3D12_SHADER_VISIBILITY_ALL;
            prepare(slot, write ? D3D12_RESOURCE_STATE_UNORDERED_ACCESS
                                : D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
            ids[k] = slot;
        }
        D3D12_ROOT_SIGNATURE_DESC desc{n, params.data(), 0, nullptr, D3D12_ROOT_SIGNATURE_FLAG_NONE};
        ComPtr<ID3DBlob> signature;
        check(D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &signature, nullptr));
        check(batch.gpu->CreateRootSignature(0, signature->GetBufferPointer(), signature->GetBufferSize(),
                                             IID_PPV_ARGS(&roots[j])));
        auto code = batch.file(shader);
        D3D12_COMPUTE_PIPELINE_STATE_DESC state{};
        state.pRootSignature = roots[j].Get();
        state.CS = {code.data(), code.size()};
        check(batch.gpu->CreateComputePipelineState(&state, IID_PPV_ARGS(&pipelines[j])));
        cmd->SetComputeRootSignature(roots[j].Get());
        cmd->SetPipelineState(pipelines[j].Get());
        for (unsigned k = 0; k < n; ++k) {
            auto addr = buffers[ids[k]]->GetGPUVirtualAddress();
            if (k + 1 == n)
                cmd->SetComputeRootUnorderedAccessView(k, addr);
            else
                cmd->SetComputeRootShaderResourceView(k, addr);
        }
        cmd->Dispatch(x, y, z);
        initialized[ids.back()] = true;
    }
    if (!initialized[outSlot] || capacities[outSlot] < outBytes)
        throw std::runtime_error("Invalid result slot");
    prepare(outSlot, D3D12_RESOURCE_STATE_COPY_SOURCE);
    auto dst = batch.buffer(outBytes, true);
    cmd->CopyBufferRegion(dst.Get(), 0, buffers[outSlot].Get(), 0, outBytes);
    batch.submit();
    result.values.resize(count);
    void *data = nullptr;
    check(dst->Map(0, nullptr, &data));
    std::memcpy(result.values.data(), data, outBytes);
    D3D12_RANGE none{};
    dst->Unmap(0, &none);
    for (float v : result.values)
        if (!std::isfinite(v))
            throw std::runtime_error("Non-finite GPU output");
    return result;
}
