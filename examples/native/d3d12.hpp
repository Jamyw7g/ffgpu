// Standalone Direct3D 12 consumer for trusted FFGPU compute, picture and scene exports.
// The generated DXIL indices mirror the manifest without needing a JSON dependency.
#pragma once
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <filesystem>
#include <map>
#include <optional>
#include <tuple>
#include <stdexcept>
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_4.h>
#include <wrl/client.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <string>
#include <sstream>
#include <vector>

using Microsoft::WRL::ComPtr;
using Resource = ComPtr<ID3D12Resource>;
using Bytes = std::vector<uint8_t>;
static void check(HRESULT hr) {
    if (FAILED(hr)) {
        std::cerr << "HRESULT 0x" << std::hex << (unsigned)hr << std::dec << std::endl;
        throw std::runtime_error("D3D12 call failed");
    }
}
static Bytes readBytes(const std::filesystem::path &name) {
    std::ifstream stream(name, std::ios::binary | std::ios::ate);
    if (!stream || stream.tellg() <= 0)
        throw std::runtime_error("Missing " + name.u8string());
    Bytes data((size_t)stream.tellg());
    stream.seekg(0);
    if (!stream.read((char *)data.data(), data.size()))
        throw std::runtime_error("Cannot read " + name.u8string());
    return data;
}

struct D3DFrame {
    unsigned width, height;
    Bytes color, depth;
};

struct D3DPicture {
    unsigned width = 0, height = 0;
    std::string vertex, fragment;
    std::vector<unsigned> slots;
    std::vector<D3DFrame> inputs;
};

// A request owns its command objects and keeps uploads alive until fence completion.
struct D3DBatch {
    std::filesystem::path dir;
    ComPtr<ID3D12Device> gpu;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> alloc;
    ComPtr<ID3D12GraphicsCommandList> cmd;
    std::vector<Resource> resources;
    D3DBatch(const std::filesystem::path &path, bool warp) : dir(path) {
        ComPtr<IDXGIAdapter> adapter;
        if (warp) {
            ComPtr<IDXGIFactory4> factory;
            check(CreateDXGIFactory1(IID_PPV_ARGS(&factory)));
            check(factory->EnumWarpAdapter(IID_PPV_ARGS(&adapter)));
        }
        check(D3D12CreateDevice(adapter.Get(), D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(&gpu)));
        D3D12_COMMAND_QUEUE_DESC queueInfo{};
        check(gpu->CreateCommandQueue(&queueInfo, IID_PPV_ARGS(&queue)));
        check(gpu->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&alloc)));
        check(gpu->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, alloc.Get(), nullptr,
                                     IID_PPV_ARGS(&cmd)));
    }
    Bytes file(const std::string &name) {
        if (name.empty() || name.find_first_of("/\\:") != std::string::npos || name == "." || name == "..")
            throw std::runtime_error("Expected a local package filename");
        return readBytes(dir / name);
    }
    Resource resource(D3D12_HEAP_TYPE heap, D3D12_RESOURCE_DESC desc, D3D12_RESOURCE_STATES initial) {
        D3D12_HEAP_PROPERTIES props{};
        props.Type = heap;
        props.CreationNodeMask = props.VisibleNodeMask = 1;
        Resource r;
        check(gpu->CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, initial, nullptr,
                                           IID_PPV_ARGS(&r)));
        resources.push_back(r);
        return r;
    }
    Resource buffer(UINT64 len, bool read = false) {
        D3D12_RESOURCE_DESC d{};
        d.Dimension = D3D12_RESOURCE_DIMENSION_BUFFER;
        d.Width = len;
        d.Height = d.DepthOrArraySize = d.MipLevels = d.SampleDesc.Count = 1;
        d.Layout = D3D12_TEXTURE_LAYOUT_ROW_MAJOR;
        return resource(read ? D3D12_HEAP_TYPE_READBACK : D3D12_HEAP_TYPE_UPLOAD, d,
                        read ? D3D12_RESOURCE_STATE_COPY_DEST : D3D12_RESOURCE_STATE_GENERIC_READ);
    }
    Resource upload(const Bytes &data) {
        auto r = buffer((data.size() + 255) & ~size_t(255));
        void *ptr = nullptr;
        D3D12_RANGE none{};
        check(r->Map(0, &none, &ptr));
        memcpy(ptr, data.data(), data.size());
        r->Unmap(0, nullptr);
        return r;
    }
    void transition(ID3D12Resource *r, D3D12_RESOURCE_STATES before, D3D12_RESOURCE_STATES after) {
        D3D12_RESOURCE_BARRIER b{};
        b.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
        b.Transition = {r, 0, before, after};
        cmd->ResourceBarrier(1, &b);
    }
    void submit() {
        check(cmd->Close());
        ID3D12CommandList *lists[] = {cmd.Get()};
        queue->ExecuteCommandLists(1, lists);
        ComPtr<ID3D12Fence> fence;
        check(gpu->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)));
        check(queue->Signal(fence.Get(), 1));
        check(fence->SetEventOnCompletion(1, nullptr));
        check(gpu->GetDeviceRemovedReason());
    }

    D3DFrame draw(bool generic, std::optional<float> time, const D3DPicture *picture = nullptr) {
        unsigned w = 0, h = 0, images = 0, draws = 0;
        bool useDepth = false;
        float clear[4]{};
        std::ifstream in;
        unsigned samples = 1;
        if (picture) {
            w = picture->width;
            h = picture->height;
            images = static_cast<unsigned>(picture->inputs.size());
            if (images > 2 || images != picture->slots.size())
                throw std::runtime_error("Wrong input image count");
        } else {
            in.open(dir / (generic ? "generic.dx12" : "scene.dx12"));
            std::string header;
            std::getline(in, header);
            std::istringstream config(header);
            if (!(config >> w >> h >> clear[0] >> clear[1] >> clear[2] >> clear[3] >> useDepth >> images >>
                  draws) ||
                !w || !h || w > 16384 || h > 16384 || draws < 1 || draws > 4096 || images > 20480)
                throw std::runtime_error("Expected a scene index. Export with -t d3d --dxc dxc");
            config >> std::ws;
            if (!config.eof() && !(config >> samples))
                throw std::runtime_error("Invalid scene sample count");
        }
        if (!w || !h || w > 16384 || h > 16384)
            throw std::runtime_error("Invalid dimensions");
        unsigned grid = samples == 4 ? 2 : samples == 16 ? 4 : 1;
        if (samples != grid * grid || w * grid > 16384 || h * grid > 16384)
            throw std::runtime_error("Invalid supersampled dimensions");
        const bool aa = grid != 1;
        auto texture = [&](unsigned width, unsigned height, DXGI_FORMAT format, D3D12_RESOURCE_FLAGS flags,
                           D3D12_RESOURCE_STATES state) {
            D3D12_RESOURCE_DESC d{};
            d.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE2D;
            d.Width = width;
            d.Height = height;
            d.DepthOrArraySize = d.MipLevels = d.SampleDesc.Count = 1;
            d.Format = format;
            d.Flags = flags;
            return resource(D3D12_HEAP_TYPE_DEFAULT, d, state);
        };
        auto heap = [&](D3D12_DESCRIPTOR_HEAP_TYPE type, unsigned count, bool visible = false) {
            D3D12_DESCRIPTOR_HEAP_DESC d{};
            d.Type = type;
            d.NumDescriptors = count;
            d.Flags = visible ? D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE : D3D12_DESCRIPTOR_HEAP_FLAG_NONE;
            ComPtr<ID3D12DescriptorHeap> r;
            check(gpu->CreateDescriptorHeap(&d, IID_PPV_ARGS(&r)));
            return r;
        };
        constexpr auto rgba = DXGI_FORMAT_R8G8B8A8_UNORM;
        constexpr auto depth = DXGI_FORMAT_D32_FLOAT;
        auto colorTarget = texture(w * grid, h * grid, rgba, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                                   D3D12_RESOURCE_STATE_RENDER_TARGET);
        auto depthTarget =
            picture ? Resource{}
                    : texture(w * grid, h * grid, aa ? DXGI_FORMAT_R32_TYPELESS : depth,
                              D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        auto rtvHeap = heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1),
             dsvHeap = heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV, 1);
        auto rtv = rtvHeap->GetCPUDescriptorHandleForHeapStart(),
             dsv = dsvHeap->GetCPUDescriptorHandleForHeapStart();
        gpu->CreateRenderTargetView(colorTarget.Get(), nullptr, rtv);
        D3D12_DEPTH_STENCIL_VIEW_DESC depthView{};
        depthView.Format = depth;
        depthView.ViewDimension = D3D12_DSV_DIMENSION_TEXTURE2D;
        if (!picture)
            gpu->CreateDepthStencilView(depthTarget.Get(), &depthView, dsv);
        // t0 and t1 hold resolve inputs. Mesh shaders use t1..t5.
        auto srvHeap = heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, std::max(1u, draws + aa) * 6, true);
        UINT stride = gpu->GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        std::vector<Resource> maps;
        for (unsigned j = 0; j < images; ++j) {
            unsigned x, y;
            Bytes stored;
            if (picture) {
                x = picture->inputs[j].width;
                y = picture->inputs[j].height;
            } else {
                std::string path;
                if (!(in >> x >> y >> path))
                    throw std::runtime_error("Bad scene texture");
                stored = file(path);
            }
            if (!x || !y || x > 16384 || y > 16384)
                throw std::runtime_error("Bad texture size");
            auto img = texture(x, y, rgba, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
            const auto &data = picture ? picture->inputs[j].color : stored;
            if (data.size() != x * y * 4)
                throw std::runtime_error("Incorrect RGBA8 size");
            unsigned pitch = (x * 4 + 255) & ~255u;
            Bytes padded(pitch * y);
            for (unsigned row = 0; row < y; ++row)
                memcpy(&padded[pitch * row], &data[x * 4 * row], 4 * x);
            auto tmp = upload(padded);
            D3D12_TEXTURE_COPY_LOCATION src{}, dst{};
            src.pResource = tmp.Get();
            src.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
            src.PlacedFootprint.Footprint = {rgba, x, y, 1, pitch};
            dst.pResource = img.Get();
            dst.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
            cmd->CopyTextureRegion(&dst, 0, 0, 0, &src, nullptr);
            transition(img.Get(), D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
            maps.push_back(img);
        }

        D3D12_DESCRIPTOR_RANGE range{D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 6, 0, 0, 0};
        D3D12_ROOT_PARAMETER roots[2]{};
        roots[0].ParameterType = D3D12_ROOT_PARAMETER_TYPE_CBV;
        roots[0].Descriptor = {0, 0};
        roots[0].ShaderVisibility = D3D12_SHADER_VISIBILITY_ALL;
        roots[1].ParameterType = D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE;
        roots[1].DescriptorTable = {1, &range};
        roots[1].ShaderVisibility = D3D12_SHADER_VISIBILITY_PIXEL;
        D3D12_ROOT_SIGNATURE_DESC rootInfo{picture ? 1u : 2u, picture ? &roots[1] : roots, 0, nullptr,
                                           D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT};
        ComPtr<ID3DBlob> signature;
        check(D3D12SerializeRootSignature(&rootInfo, D3D_ROOT_SIGNATURE_VERSION_1, &signature, nullptr));
        ComPtr<ID3D12RootSignature> root;
        check(gpu->CreateRootSignature(0, signature->GetBufferPointer(), signature->GetBufferSize(),
                                       IID_PPV_ARGS(&root)));
        cmd->SetGraphicsRootSignature(root.Get());
        ID3D12DescriptorHeap *heaps[] = {srvHeap.Get()};
        cmd->SetDescriptorHeaps(1, heaps);
        D3D12_VIEWPORT viewport{0, 0, (float)(w * grid), (float)(h * grid), 0, 1};
        D3D12_RECT scissor{0, 0, (LONG)(w * grid), (LONG)(h * grid)};
        cmd->RSSetViewports(1, &viewport);
        cmd->RSSetScissorRects(1, &scissor);
        cmd->OMSetRenderTargets(1, &rtv, FALSE, picture ? nullptr : &dsv);
        cmd->ClearRenderTargetView(rtv, clear, 0, nullptr);
        if (!picture)
            cmd->ClearDepthStencilView(dsv, D3D12_CLEAR_FLAG_DEPTH, 1, 0, 0, nullptr);
        cmd->IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        D3D12_INPUT_ELEMENT_DESC fields[] = {
            {"LOC", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, 0, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0},
            {"LOC", 1, DXGI_FORMAT_R32G32B32_FLOAT, 0, 12, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0},
            {"LOC", 2, DXGI_FORMAT_R32G32_FLOAT, 0, 24, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0},
            {"LOC", 3, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 32, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0},
            {"LOC", 4, DXGI_FORMAT_R32G32B32A32_FLOAT, 0, 48, D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, 0}};
        std::map<std::tuple<std::string, std::string, bool, bool>, ComPtr<ID3D12PipelineState>> pipelines;
        std::map<std::string, std::pair<Resource, UINT>> geometry;
        auto meshBuffer = [&](const std::string &name) {
            if (!geometry.count(name)) {
                auto data = file(name);
                if (data.size() > UINT_MAX)
                    throw std::runtime_error("Oversized mesh buffer");
                geometry[name] = {upload(data), (UINT)data.size()};
            }
            return geometry.at(name);
        };
        auto setPipeline = [&](const std::string &vs, const std::string &ps, bool blend, bool write,
                               bool fullscreen) {
            auto &pipeline = pipelines[std::make_tuple(vs, ps, blend, write)];
            if (!pipeline) {
                auto vert = file(vs), frag = file(ps);
                D3D12_GRAPHICS_PIPELINE_STATE_DESC state{};
                state.pRootSignature = root.Get();
                state.VS = {vert.data(), vert.size()};
                state.PS = {frag.data(), frag.size()};
                if (!fullscreen)
                    state.InputLayout = {fields, 5};
                state.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
                state.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
                state.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
                state.RasterizerState.DepthClipEnable = TRUE;
                state.SampleMask = UINT_MAX;
                state.SampleDesc.Count = state.NumRenderTargets = 1;
                state.RTVFormats[0] = rgba;
                state.DSVFormat = picture ? DXGI_FORMAT_UNKNOWN : depth;
                auto &z = state.DepthStencilState;
                z.DepthEnable = !picture && (fullscreen || useDepth);
                z.DepthWriteMask = write ? D3D12_DEPTH_WRITE_MASK_ALL : D3D12_DEPTH_WRITE_MASK_ZERO;
                z.DepthFunc = fullscreen ? D3D12_COMPARISON_FUNC_ALWAYS : D3D12_COMPARISON_FUNC_LESS;
                z.FrontFace = z.BackFace = {D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_KEEP, D3D12_STENCIL_OP_KEEP,
                                            D3D12_COMPARISON_FUNC_ALWAYS};
                auto &c = state.BlendState.RenderTarget[0];
                c.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL;
                c.BlendEnable = blend;
                c.SrcBlend = D3D12_BLEND_SRC_ALPHA;
                c.SrcBlendAlpha = D3D12_BLEND_ONE;
                c.DestBlend = c.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
                c.BlendOp = c.BlendOpAlpha = D3D12_BLEND_OP_ADD;
                c.LogicOp = D3D12_LOGIC_OP_NOOP;
                check(gpu->CreateGraphicsPipelineState(&state, IID_PPV_ARGS(&pipeline)));
            }
            cmd->SetPipelineState(pipeline.Get());
        };
        if (picture) {
            auto cpu = srvHeap->GetCPUDescriptorHandleForHeapStart();
            D3D12_SHADER_RESOURCE_VIEW_DESC srv{};
            srv.Format = rgba;
            srv.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
            srv.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
            srv.Texture2D.MipLevels = 1;
            for (unsigned k = 0; k < 6; ++k) {
                auto it = std::find(picture->slots.begin(), picture->slots.end(), k);
                ID3D12Resource *source =
                    it == picture->slots.end() ? nullptr : maps.at(it - picture->slots.begin()).Get();
                gpu->CreateShaderResourceView(source, &srv, cpu);
                cpu.ptr += stride;
            }
            cmd->SetGraphicsRootDescriptorTable(0, srvHeap->GetGPUDescriptorHandleForHeapStart());
            setPipeline(picture->vertex, picture->fragment, false, false, true);
            cmd->DrawInstanced(3, 1, 0, 0);
        }
        for (unsigned j = 0; j < draws; ++j) {
            std::string vs, ps, v, i, u;
            UINT count;
            bool blend, write;
            if (!(in >> vs >> ps >> v >> i >> count >> u >> blend >> write))
                throw std::runtime_error("Missing draw");
            auto vertices = meshBuffer(v), indices = meshBuffer(i);
            auto uniform = file(u);
            if (vertices.second % 64 || count % 3 || indices.second != size_t(count) * 4 ||
                uniform.size() != 560)
                throw std::runtime_error("Bad mesh or uniform layout");
            if (time)
                memcpy(uniform.data() + 204, &*time, sizeof(float));
            setPipeline(vs, ps, blend, write, false);
            cmd->SetGraphicsRootConstantBufferView(0, upload(uniform)->GetGPUVirtualAddress());
            D3D12_SHADER_RESOURCE_VIEW_DESC srv{};
            srv.Format = rgba;
            srv.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
            srv.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
            srv.Texture2D.MipLevels = 1;
            auto cpu = srvHeap->GetCPUDescriptorHandleForHeapStart();
            auto table = srvHeap->GetGPUDescriptorHandleForHeapStart();
            cpu.ptr += stride * j * 6;
            table.ptr += stride * j * 6;
            gpu->CreateShaderResourceView(nullptr, &srv, cpu);
            cpu.ptr += stride;
            for (unsigned k = 0; k < 5; ++k) {
                int index;
                if (!(in >> index))
                    throw std::runtime_error("Missing texture index");
                gpu->CreateShaderResourceView(index < 0 ? nullptr : maps.at(index).Get(), &srv, cpu);
                cpu.ptr += stride;
            }
            cmd->SetGraphicsRootDescriptorTable(1, table);
            D3D12_VERTEX_BUFFER_VIEW vb{vertices.first->GetGPUVirtualAddress(), vertices.second, 64};
            D3D12_INDEX_BUFFER_VIEW ib{indices.first->GetGPUVirtualAddress(), indices.second,
                                       DXGI_FORMAT_R32_UINT};
            cmd->IASetVertexBuffers(0, 1, &vb);
            cmd->IASetIndexBuffer(&ib);
            cmd->DrawIndexedInstanced(count, 1, 0, 0, 0);
        }
        if (aa) {
            transition(colorTarget.Get(), D3D12_RESOURCE_STATE_RENDER_TARGET,
                       D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
            transition(depthTarget.Get(), D3D12_RESOURCE_STATE_DEPTH_WRITE,
                       D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
            auto cpu = srvHeap->GetCPUDescriptorHandleForHeapStart();
            auto table = srvHeap->GetGPUDescriptorHandleForHeapStart();
            cpu.ptr += stride * draws * 6;
            table.ptr += stride * draws * 6;
            D3D12_SHADER_RESOURCE_VIEW_DESC srv{};
            srv.Shader4ComponentMapping = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
            srv.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
            srv.Texture2D.MipLevels = 1;
            for (unsigned k = 0; k < 6; ++k) {
                srv.Format = k == 1 ? DXGI_FORMAT_R32_FLOAT : rgba;
                auto input = k == 0 ? colorTarget.Get() : k == 1 ? depthTarget.Get() : nullptr;
                gpu->CreateShaderResourceView(input, &srv, cpu);
                cpu.ptr += stride;
            }
            cmd->SetGraphicsRootDescriptorTable(1, table);
            // The resource list retains both raster textures until the queue is idle.
            colorTarget = texture(w, h, rgba, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                                  D3D12_RESOURCE_STATE_RENDER_TARGET);
            depthTarget =
                texture(w, h, depth, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_STATE_DEPTH_WRITE);
            gpu->CreateRenderTargetView(colorTarget.Get(), nullptr, rtv);
            gpu->CreateDepthStencilView(depthTarget.Get(), nullptr, dsv);
            cmd->OMSetRenderTargets(1, &rtv, FALSE, &dsv);
            viewport.Width = (float)w;
            viewport.Height = (float)h;
            cmd->RSSetViewports(1, &viewport);
            scissor.right = (LONG)w;
            scissor.bottom = (LONG)h;
            cmd->RSSetScissorRects(1, &scissor);
            setPipeline("resolve.vert.dxil", "resolve.frag.dxil", false, true, true);
            cmd->DrawInstanced(3, 1, 0, 0);
        }
        auto copy = [&](Resource r, D3D12_RESOURCE_STATES before) {
            transition(r.Get(), before, D3D12_RESOURCE_STATE_COPY_SOURCE);
            D3D12_TEXTURE_COPY_LOCATION dst{}, src{};
            dst.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
            auto desc = r->GetDesc();
            UINT64 len = 0;
            gpu->GetCopyableFootprints(&desc, 0, 1, 0, &dst.PlacedFootprint, nullptr, nullptr, &len);
            auto out = buffer(len, true);
            dst.pResource = out.Get();
            src.pResource = r.Get();
            src.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
            cmd->CopyTextureRegion(&dst, 0, 0, 0, &src, nullptr);
            return std::pair{out, dst.PlacedFootprint.Footprint.RowPitch};
        };
        auto pixels = copy(colorTarget, D3D12_RESOURCE_STATE_RENDER_TARGET);
        std::pair<Resource, UINT> zbuf;
        if (!picture)
            zbuf = copy(depthTarget, D3D12_RESOURCE_STATE_DEPTH_WRITE);
        submit();
        auto read = [&](std::pair<Resource, UINT> r) {
            void *data = nullptr;
            check(r.first->Map(0, nullptr, &data));
            Bytes result(w * h * 4);
            for (unsigned y = 0; y < h; y++)
                memcpy(&result[y * w * 4], (uint8_t *)data + y * r.second, w * 4);
            D3D12_RANGE none{};
            r.first->Unmap(0, &none);
            return result;
        };
        return {w, h, read(pixels), picture ? Bytes{} : read(zbuf)};
    }
};

inline D3DFrame drawScene(const std::filesystem::path &dir, bool warp, bool generic,
                          std::optional<float> time = {}) {
    return D3DBatch(dir, warp).draw(generic, time);
}
