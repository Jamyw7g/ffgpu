#ifndef FFGPU_H
#define FFGPU_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct FFProgram FFProgram;
typedef struct {
    const char *name;
    const uint32_t *dims; /* row-major shape, NULL for scalars */
    size_t rank;
    const float *data;
    size_t count; /* number of floats */
} FFInput;

typedef struct {
    uint32_t width, height;
    const uint8_t *data;
    size_t bytes;
} FFImage;
/* Shared compiler and runtime API. Zero-initialize FFSource. Provide exactly
 * one of file and source. Paths and strings are UTF-8. Samples are 1, 4 or 16,
 * or 0 for the language default. Set both dimensions or leave both at 0.
 * kind can be NULL, "compute", "render" or "scene". Only names and shapes of
 * declarations are read by the compiler. The compiler needs no GPU. */
typedef struct FFModule FFModule;
typedef struct FFRuntime FFRuntime;
typedef struct FFJob FFJob;
typedef struct FFResult FFResult;
typedef struct {
    const char *file, *source, *asset_root, *kind;
    uint32_t width, height, samples_per_pixel;
    const FFInput *declarations;
    size_t count;
} FFSource;
FFModule *ffgpu_compile(const FFSource *desc);
int ffgpu_export(const FFModule *module, const char *targets, const char *directory,
                 int variants, const char *dxc);
/* Also generate native C++17 encoders. The file is NAME.TARGET.hpp.
 * Use Objective-C++ for the Metal encoder. NULL omits the native headers. */
int ffgpu_export_cpp(const FFModule *module, const char *targets, const char *directory,
                     int variants, const char *dxc, const char *name);
void ffgpu_module_free(FFModule *module);

/* Emit directly into memory. The package owns all file views, including their
 * UTF-8 names. File data may be binary and is not null-terminated. */
typedef struct FFPackage FFPackage;
typedef struct {
    const char *name;
    const uint8_t *data;
    size_t size;
} FFFile;
FFPackage *ffgpu_emit(const FFModule *module, const char *targets, int variants);
FFPackage *ffgpu_emit_cpp(const FFModule *module, const char *targets, int variants, const char *name);
size_t ffgpu_package_count(const FFPackage *package);
int ffgpu_package_file(const FFPackage *package, size_t index, FFFile *file);
void ffgpu_package_free(FFPackage *package);


#ifndef FFGPU_COMPILER_ONLY
/* "auto" selects an available GPU and permits a CPU fallback. Explicit
 * devices never silently switch. Jobs retain all resources they need even
 * after the module or runtime is freed. Use handles on the creating thread. */
FFRuntime *ffgpu_runtime_create(const char *device);
const char *ffgpu_runtime_device(const FFRuntime *runtime);
void ffgpu_runtime_free(FFRuntime *runtime);
FFJob *ffgpu_prepare(const FFRuntime *runtime, const FFModule *module,
                     const FFInput *inputs, size_t count, const FFImage *images, size_t image_count);
int ffgpu_job_write(FFJob *job, const char *name, const float *data, size_t count);
int ffgpu_job_upload(FFJob *job, const FFImage *images, size_t count);
/* Append an image filter to a picture or scene. The job retains the filter,
 * reads the previous color directly on the GPU, and returns FF_RENDER.
 * The original job still receives uploads, camera and time updates. */
int ffgpu_job_filter(FFJob *job, const char *source);
int ffgpu_job_then(FFJob *job, const FFModule *picture);
int ffgpu_job_set_time(FFJob *job, float seconds);
int ffgpu_job_set_camera(FFJob *job, const float eye[3], const float target[3]);
void ffgpu_job_free(FFJob *job);

/* Views remain valid until their own result is freed, including across runs.
 * Tensor values and optional D32 depth use f32. Color is top-down RGBA8. */
enum { FF_COMPUTE = 1, FF_RENDER = 2, FF_SCENE = 3 };
typedef struct {
    uint32_t kind, width, height;
    const uint32_t *dims;
    size_t rank;
    const float *values;
    size_t count;
    const uint8_t *rgba;
    const float *depth;
} FFOutput;
FFResult *ffgpu_job_run(FFJob *job, FFOutput *output);
int ffgpu_result_save_png(const FFResult *result, const char *path);
void ffgpu_result_free(FFResult *result);

/* Compatibility APIs for callers with a fixed program kind. */
/* UTF-8 source and names. All inputs are copied before returning.
 * device: "auto", "cpu", "gpu", "metal", "vulkan", "d3d", or "opengl".
 * "auto" allows CPU fallback. Returns NULL on failure. */
FFProgram *ffgpu_create(const char *source, const FFInput *inputs, size_t n, const char *device);
/* One caller at a time per program. All pointers except dims of a scalar must
 * be valid and properly aligned. Status functions return 0 on success, -1 on error. */
int ffgpu_write(FFProgram *program, const char *name, const float *values, size_t count);
int ffgpu_run(FFProgram *program, float *output, size_t count);
size_t ffgpu_output_count(const FFProgram *program);
/* Borrowed metadata remains valid until ffgpu_free. A scalar has rank 0. */
const uint32_t *ffgpu_shape(const FFProgram *program, size_t *rank);
const char *ffgpu_device(const FFProgram *program);
void ffgpu_free(FFProgram *program);
/* Picture API. Pixels are tightly packed, top-down, straight RGBA8.
 * Pass one FFImage for each live input, in image / image2 order. Use NULL and
 * count 0 for a procedural drawing. Input bytes are copied before returning.
 * Each dimension is 1..16384, subject to device limits. One caller per renderer at a time. */
typedef struct FFRenderer FFRenderer;
FFRenderer *ffgpu_renderer_create(const char *source, uint32_t width, uint32_t height,
                                  const FFImage *images, size_t count, const char *device);
const char *ffgpu_renderer_device(const FFRenderer *renderer);
/* Replace all inputs, preserving their original dimensions. */
int ffgpu_renderer_write(FFRenderer *renderer, const FFImage *images, size_t count);
/* Both functions draw a new frame. bytes must be exactly width * height * 4. */
int ffgpu_render(FFRenderer *renderer, uint8_t *output, size_t bytes);
int ffgpu_render_png(FFRenderer *renderer, const char *path);
void ffgpu_renderer_free(FFRenderer *renderer);

/* Static mesh scenes. Source, file paths and asset directories are UTF-8.
 * NULL asset_root selects the current working directory. Model and texture
 * data are copied during creation. Use each handle on its creating thread.
 * Calls that return int return 0 on success, -1 on failure. */
typedef struct FFScene FFScene;
FFScene *ffgpu_scene_create(const char *source, const char *asset_root,
                            uint32_t width, uint32_t height, const char *device);
FFScene *ffgpu_scene_load(const char *ff_file, uint32_t width, uint32_t height, const char *device);
const char *ffgpu_scene_device(const FFScene *scene);
int ffgpu_scene_set_time(FFScene *scene, float seconds);
int ffgpu_scene_set_camera(FFScene *scene, const float eye[3], const float target[3]);
/* Write width*height*4 top-down RGBA8 bytes. Optional depth is width*height
 * floats in [0,1] (clear value 1). Pass NULL and 0 to skip the depth copy. */
int ffgpu_scene_render(FFScene *scene, uint8_t *rgba, size_t bytes, float *depth, size_t depth_count);
/* depth_png may be NULL. The depth preview scales visible values to grayscale. */
int ffgpu_scene_render_png(FFScene *scene, const char *color_png, const char *depth_png);
void ffgpu_scene_free(FFScene *scene);

#endif /* FFGPU_COMPILER_ONLY */

/* Thread-local error. Copy before calling another FFGPU function. */
const char *ffgpu_error(void);
#ifdef __cplusplus
}
#endif
#endif
