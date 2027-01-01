// Compile in an x64 developer prompt with scripts\build-native.cmd.
#include "d3d12_compute.hpp"
#include <wincodec.h>
#include <cwchar>

namespace fs = std::filesystem;
static void makeParents(const fs::path &file) {
    if (file.has_parent_path())
        fs::create_directories(file.parent_path());
}

// Windows Imaging Component encodes the tightly packed, top-to-bottom RGBA8 readback.
static void writePNG(const fs::path &path, D3DFrame &result) {
    makeParents(path);
    ComPtr<IWICImagingFactory> factory;
    check(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&factory)));
    ComPtr<IWICStream> stream;
    check(factory->CreateStream(&stream));
    check(stream->InitializeFromFilename(path.c_str(), GENERIC_WRITE));
    ComPtr<IWICBitmapEncoder> encoder;
    check(factory->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder));
    check(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache));
    ComPtr<IWICBitmapFrameEncode> image;
    check(encoder->CreateNewFrame(&image, nullptr));
    check(image->Initialize(nullptr));
    check(image->SetSize(result.width, result.height));
    auto format = GUID_WICPixelFormat32bppRGBA;
    check(image->SetPixelFormat(&format));
    if (!IsEqualGUID(format, GUID_WICPixelFormat32bppRGBA))
        throw std::runtime_error("RGBA8 not supported");
    check(image->WritePixels(result.height, result.width * 4, static_cast<UINT>(result.color.size()),
                             result.color.data()));
    check(image->Commit());
    check(encoder->Commit());
}

// WIC converts PNG/JPEG inputs to the same tightly packed format as texture exports.
static D3DFrame readImage(const fs::path &path) {
    ComPtr<IWICImagingFactory> factory;
    check(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&factory)));
    ComPtr<IWICBitmapDecoder> decoder;
    check(factory->CreateDecoderFromFilename(path.c_str(), nullptr, GENERIC_READ,
                                             WICDecodeMetadataCacheOnDemand, &decoder));
    ComPtr<IWICBitmapFrameDecode> frame;
    check(decoder->GetFrame(0, &frame));
    ComPtr<IWICFormatConverter> convert;
    check(factory->CreateFormatConverter(&convert));
    check(convert->Initialize(frame.Get(), GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, nullptr, 0,
                              WICBitmapPaletteTypeCustom));
    D3DFrame result{};
    check(convert->GetSize(&result.width, &result.height));
    if (!result.width || !result.height || result.width > 16384 || result.height > 16384)
        throw std::runtime_error("Invalid input dimensions");
    result.color.resize(result.width * result.height * 4u);
    check(convert->CopyPixels(nullptr, result.width * 4, static_cast<UINT>(result.color.size()),
                              result.color.data()));
    return result;
}

static void parseTensor(std::wstring text, TensorInputs &inputs) {
    auto split = text.find(L'=');
    if (!split || split == std::wstring::npos || split + 1 == text.size())
        throw std::runtime_error("Expected --tensor NAME=1,2,3 or --tensor NAME=@file.f32");
    const auto name = fs::path(text.substr(0, split)).u8string();
    const auto source = text.substr(split + 1);
    std::vector<float> data;
    if (source.front() == L'@') {
        const auto raw = readBytes(source.substr(1));
        if (raw.size() % 4)
            throw std::runtime_error("Expected raw f32 values");
        data.resize(raw.size() / 4);
        std::memcpy(data.data(), raw.data(), raw.size());
    } else {
        std::wistringstream values(source);
        float x;
        while (values >> x) {
            data.push_back(x);
            if (values.eof())
                break;
            if (values.get() != L',')
                throw std::runtime_error("Use comma-separated numbers");
        }
        if (values.fail() || data.empty())
            throw std::runtime_error("Invalid tensor values");
    }
    for (float x : data)
        if (!std::isfinite(x))
            throw std::runtime_error("Invalid tensor values");
    if (!inputs.emplace(name, std::move(data)).second)
        throw std::runtime_error("Duplicate input " + name);
}

static void printTensor(const TensorResult &tensor, bool full) {
    std::cout << "{\"shape\":[";
    for (size_t i = 0; i < tensor.shape.size(); ++i)
        std::cout << (i ? "," : "") << tensor.shape[i];
    std::cout << "],\"values\":[" << std::setprecision(std::numeric_limits<float>::max_digits10);
    const auto n = full ? tensor.values.size() : std::min<size_t>(16, tensor.values.size());
    for (size_t i = 0; i < n; ++i)
        std::cout << (i ? "," : "") << tensor.values[i];
    std::cout << "],\"truncated\":" << (n < tensor.values.size() ? "true" : "false") << "}\n";
}

static D3DFrame drawPicture(const fs::path &dir, bool warp, std::istream &in,
                            const std::vector<fs::path> &images) {
    unsigned n = 0;
    D3DPicture picture;
    if (!(in >> picture.width >> picture.height >> n >> picture.vertex >> picture.fragment) || n > 2 ||
        n != images.size())
        throw std::runtime_error("Use -i once per required image in binding order");
    for (unsigned j = 0; j < n; ++j) {
        unsigned slot;
        if (!(in >> slot) || slot > 1)
            throw std::runtime_error("Bad texture binding");
        picture.slots.push_back(slot);
        picture.inputs.push_back(readImage(images[j]));
    }
    return D3DBatch(dir, warp).draw(false, {}, &picture);
}

int wmain(int argc, wchar_t **argv) {
    if (argc < 2 || std::wstring(argv[1]) == L"--help") {
        std::cout << "Usage: ffgpu-d3d12.exe <package-dir> [--warp]\n"
                     "  compute  [--tensor x=-3,-1,0,2,5] [--tensor w=@weights.f32] [--full]\n"
                     "  picture  [-i input.png] [-i second.png] -o output.png\n"
                     "  scene    -o output.png [--depth-raw depth.f32] [--time SECONDS] [--generic]\n";
        return argc < 2 ? 2 : 0;
    }
    try {
        bool warp = false, generic = false, full = false;
        const fs::path dir = argv[1];
        std::ifstream index(dir / "program.dx12");
        std::string tag, kind;
        if (index) {
            if (!(index >> tag >> kind) || tag != "FFGPU1" ||
                (kind != "compute" && kind != "render" && kind != "scene"))
                throw std::runtime_error("Invalid DXIL index");
        } else if (fs::is_regular_file(dir / "scene.dx12")) {
            kind = "scene";
        } else
            throw std::runtime_error("Compile with -t d3d --dxc dxc to create this package");
        std::vector<fs::path> images;
        TensorInputs tensors;
        fs::path output, depth;
        std::optional<float> time;
        for (int i = 2; i < argc; ++i) {
            std::wstring opt = argv[i];
            auto next = [&]() {
                if (++i == argc)
                    throw std::runtime_error("Missing option value");
                return argv[i];
            };
            if (opt == L"--warp")
                warp = true;
            else if (opt == L"--tensor" && kind == "compute")
                parseTensor(next(), tensors);
            else if (opt == L"--full" && kind == "compute")
                full = true;
            else if (opt == L"-i" && kind == "render")
                images.emplace_back(next());
            else if (opt == L"--generic" && kind == "scene")
                generic = true;
            else if (opt == L"-o" && kind != "compute")
                output = next();
            else if (opt == L"--depth-raw" && kind == "scene")
                depth = next();
            else if (opt == L"--time" && kind == "scene") {
                const wchar_t *value = next();
                wchar_t *end = nullptr;
                time = std::wcstof(value, &end);
                if (value == end || *end || !std::isfinite(*time))
                    throw std::runtime_error("Invalid --time");
            } else
                throw std::runtime_error("Unknown option");
        }
        if (kind == "compute") {
            D3DBatch batch(dir, warp);
            printTensor(dispatchCompute(batch, index, std::move(tensors)), full);
            return 0;
        }
        for (const auto &path : images)
            if (fs::exists(output) && fs::equivalent(output, path))
                throw std::runtime_error("Output would overwrite the input");
        if (output.empty() || _wcsicmp(output.extension().c_str(), L".png") != 0)
            throw std::runtime_error("Provide an output PNG with -o");
        if (!depth.empty() && !_wcsicmp(fs::absolute(output).lexically_normal().c_str(),
                                        fs::absolute(depth).lexically_normal().c_str()))
            throw std::runtime_error("Choose separate paths for color and depth");
        D3DFrame result{};
        check(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
        try {
            result =
                kind == "render" ? drawPicture(dir, warp, index, images) : drawScene(dir, warp, generic, time);
            writePNG(output, result);
        } catch (...) {
            CoUninitialize();
            throw;
        }
        CoUninitialize();
        if (!depth.empty()) {
            makeParents(depth);
            std::ofstream out(depth, std::ios::binary);
            out.write((const char *)result.depth.data(), result.depth.size());
            out.close();
            if (!out)
                throw std::runtime_error("Cannot write depth");
        }
        std::cout << "D3D12 " << result.width << "x" << result.height << " " << output.u8string() << "\n";
        return 0;
    } catch (const std::exception &e) {
        std::cerr << e.what() << std::endl;
        return 1;
    }
}
