// C++17 wrappers for the shared compiler and runtime. Link only libffgpu.
#pragma once
#include "ffgpu.h"
#include <array>
#include <initializer_list>
#include <memory>
#include <stdexcept>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

namespace ffgpu {
namespace detail {
template <class T> inline T *require(T *p) {
    if (!p)
        throw std::runtime_error(ffgpu_error());
    return p;
}
inline void check(int status) {
    if (status != 0)
        throw std::runtime_error(ffgpu_error());
}
template <class T, void (*Free)(T *)>
using Handle = std::unique_ptr<T, std::integral_constant<decltype(Free), Free>>;
} // namespace detail

struct Options {
    uint32_t width = 0, height = 0, samples = 0;
    const char *kind = nullptr;
};
struct Tensor {
    std::string name;
    std::vector<uint32_t> shape;
    std::vector<float> values;
    Tensor() = default;
    Tensor(std::string name, std::vector<float> values) : name(std::move(name)), values(std::move(values)) {
        if (this->values.size() > UINT32_MAX)
            throw std::length_error("Input vector is too large");
        shape.push_back(static_cast<uint32_t>(this->values.size()));
    }
    Tensor(std::string name, std::vector<uint32_t> shape, std::vector<float> values)
        : name(std::move(name)), shape(std::move(shape)), values(std::move(values)) {}
};
class Inputs {
    std::vector<Tensor> tensors;
    std::vector<FFImage> images;
    friend class Program;
    friend class Runtime;
    std::vector<FFInput> raw() const {
        std::vector<FFInput> out;
        for (const auto &t : tensors)
            out.push_back({t.name.c_str(), t.shape.data(), t.shape.size(), t.values.data(), t.values.size()});
        return out;
    }

  public:
    Inputs() = default;
    Inputs(std::initializer_list<Tensor> data) : tensors(data) {}
    // Image bytes are borrowed until prepare() returns.
    static Inputs pictures(std::initializer_list<FFImage> frames) {
        Inputs inputs;
        inputs.images = frames;
        return inputs;
    }
};

// Files and text views borrow their storage from the package.
class Package {
    detail::Handle<FFPackage, ffgpu_package_free> package;
    friend class Program;
    explicit Package(FFPackage *p) : package(detail::require(p)) {}

  public:
    size_t size() const { return ffgpu_package_count(package.get()); }
    FFFile operator[](size_t index) const & {
        FFFile entry{};
        detail::check(ffgpu_package_file(package.get(), index, &entry));
        return entry;
    }
    FFFile operator[](size_t) const && = delete;
    FFFile file(std::string_view name) const & {
        for (size_t i = 0; i < size(); ++i) {
            const auto entry = (*this)[i];
            if (entry.name == name)
                return entry;
        }
        throw std::out_of_range("Missing package file: " + std::string(name));
    }
    FFFile file(std::string_view) const && = delete;
    std::string_view text(std::string_view name) const & {
        const auto entry = file(name);
        return {reinterpret_cast<const char *>(entry.data), entry.size};
    }
    std::string_view text(std::string_view) const && = delete;
};

class Program {
    detail::Handle<FFModule, ffgpu_module_free> module;
    friend class Runtime;
    friend class Job;
    Program(const char *file, const char *source, const char *root, Options opt, const Inputs &args) {
        auto declarations = args.raw();
        if (!opt.width && !opt.height && !args.images.empty()) {
            opt.width = args.images.front().width;
            opt.height = args.images.front().height;
        }
        FFSource desc{file,
                      source,
                      root,
                      opt.kind,
                      opt.width,
                      opt.height,
                      opt.samples,
                      declarations.data(),
                      declarations.size()};
        module.reset(detail::require(ffgpu_compile(&desc)));
    }

  public:
    static Program load(const char *file, Options opt = {}, const Inputs &args = {}) {
        return Program(file, nullptr, nullptr, opt, args);
    }
    static Program compile(const char *source, Options opt = {}, const Inputs &args = {},
                           const char *assetRoot = nullptr) {
        return Program(nullptr, source, assetRoot, opt, args);
    }
    // This path never opens a GPU or runs the program.
    Package emit(const char *targets = "all", bool variants = false) const {
        return Package(ffgpu_emit(module.get(), targets, variants));
    }
    Package emit_cpp(const char *name, const char *targets = "all", bool variants = false) const {
        return Package(ffgpu_emit_cpp(module.get(), targets, variants, name));
    }
    void export_cpp(const char *name, const char *targets, const char *directory, bool variants = false,
                    const char *dxc = nullptr) const {
        detail::check(ffgpu_export_cpp(module.get(), targets, directory, variants, dxc, name));
    }
    void export_to(const char *targets, const char *directory, bool variants = false,
                   const char *dxc = nullptr) const {
        detail::check(ffgpu_export(module.get(), targets, directory, variants, dxc));
    }
};

#ifndef FFGPU_COMPILER_ONLY
class Result {
    FFOutput view{};
    detail::Handle<FFResult, ffgpu_result_free> result;
    friend class Job;
    explicit Result(FFJob *job) : result(detail::require(ffgpu_job_run(job, &view))) {}

  public:
    const FFOutput *operator->() const { return &view; }
    FFImage image() const & {
        if (!view.rgba)
            throw std::logic_error("Expected an image or scene");
        return {view.width, view.height, view.rgba, size_t(view.width) * view.height * 4};
    }
    FFImage image() const && = delete;
    void save_png(const char *path) const { detail::check(ffgpu_result_save_png(result.get(), path)); }
};

class Job {
    detail::Handle<FFJob, ffgpu_job_free> job;
    friend class Runtime;
    explicit Job(FFJob *p) : job(detail::require(p)) {}

  public:
    Result run() { return Result(job.get()); }
    void write(const char *name, const float *data, size_t count) {
        detail::check(ffgpu_job_write(job.get(), name, data, count));
    }
    void write(const char *name, const std::vector<float> &values) {
        write(name, values.data(), values.size());
    }
    void upload(std::initializer_list<FFImage> images) {
        detail::check(ffgpu_job_upload(job.get(), images.begin(), images.size()));
    }
    Job &filter(const char *source) {
        detail::check(ffgpu_job_filter(job.get(), source));
        return *this;
    }
    Job &then(const Program &picture) {
        detail::check(ffgpu_job_then(job.get(), picture.module.get()));
        return *this;
    }
    void set_time(float seconds) { detail::check(ffgpu_job_set_time(job.get(), seconds)); }
    void set_camera(std::array<float, 3> eye, std::array<float, 3> target) {
        detail::check(ffgpu_job_set_camera(job.get(), eye.data(), target.data()));
    }
};

class Runtime {
    detail::Handle<FFRuntime, ffgpu_runtime_free> runtime;

  public:
    explicit Runtime(const char *device = "auto") : runtime(detail::require(ffgpu_runtime_create(device))) {}
    const char *device() const { return ffgpu_runtime_device(runtime.get()); }
    Job prepare(const Program &program, const Inputs &args = {}) const {
        auto data = args.raw();
        return Job(ffgpu_prepare(runtime.get(), program.module.get(), data.data(), data.size(),
                                 args.images.data(), args.images.size()));
    }
    Job load(const char *file, Options opt = {}, const Inputs &args = {}) const {
        return prepare(Program::load(file, opt, args), args);
    }
    Job prepare_source(const char *source, Options opt = {}, const Inputs &args = {},
                       const char *assetRoot = nullptr) const {
        return prepare(Program::compile(source, opt, args, assetRoot), args);
    }
    Result run(const Program &program, const Inputs &args = {}) const { return prepare(program, args).run(); }
    Result eval(const char *source, Options opt = {}, const Inputs &args = {},
                const char *assetRoot = nullptr) const {
        return prepare_source(source, opt, args, assetRoot).run();
    }
};
#endif // FFGPU_COMPILER_ONLY
} // namespace ffgpu
