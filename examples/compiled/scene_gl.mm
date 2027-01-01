// Build studio.ff with -t opengl --cpp studio. This sample uses CGL and ImageIO.
// An engine can substitute its own context and keep the final textures on the GPU.
#include "../native/cgl.hpp"
#include "studio.opengl.hpp"
#include "../native/image_io.hpp"

namespace scene = ff_studio::opengl;

static GLuint texture(unsigned w, unsigned h, const void *data, bool depth = false) {
    GLuint id;
    glGenTextures(1, &id);
    glBindTexture(GL_TEXTURE_2D, id);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexImage2D(GL_TEXTURE_2D, 0, depth ? GL_DEPTH_COMPONENT32F : GL_RGBA8, w, h, 0,
                 depth ? GL_DEPTH_COMPONENT : GL_RGBA, depth ? GL_FLOAT : GL_UNSIGNED_BYTE, data);
    return id;
}

static std::array<GLuint, 2> attach(unsigned w, unsigned h) {
    GLuint color = texture(w, h, nullptr);
    GLuint depth = texture(w, h, nullptr, true);
    glBindTexture(GL_TEXTURE_2D, 0);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, color, 0);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, depth, 0);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
        throw std::runtime_error("Incomplete framebuffer");
    return {color, depth};
}

static GLuint linkProgram(const scene::Pair &pair) {
    auto id = scene::make_program(pair);
    if (!id)
        throw std::runtime_error("Cannot compile or link GLSL");
    return id;
}

static void draw(NSString *assets, NSString *png, NSString *rawDepth) {
    // This offscreen context owns all objects until the example exits.
    GLContext context;
    auto buffer = [&](const char *name, size_t bytes) {
        auto data = file(assets, @(name));
        if (data.length != bytes)
            throw std::runtime_error("Asset size mismatch");
        GLuint id;
        glGenBuffers(1, &id);
        glBindBuffer(GL_COPY_WRITE_BUFFER, id);
        glBufferData(GL_COPY_WRITE_BUFFER, data.length, data.bytes, GL_STATIC_DRAW);
        return id;
    };
    std::array<GLuint, scene::programs.size()> programs{};
    for (size_t i = 0; i < programs.size(); ++i)
        programs[i] = linkProgram(scene::programs[i]);
    scene::Images images{};
    for (size_t i = 0; i < images.size(); ++i) {
        const auto &t = scene::textures[i];
        auto bytes = file(assets, @(t.file));
        if (bytes.length != size_t(t.width) * t.height * 4)
            throw std::runtime_error("Bad texture size");
        images[i] = texture(t.width, t.height, bytes.bytes);
    }
    std::array<GLuint, scene::meshes.size()> arrays{};
    glGenVertexArrays(static_cast<GLsizei>(arrays.size()), arrays.data());
    for (size_t i = 0; i < arrays.size(); ++i) {
        const auto &m = scene::meshes[i];
        auto vertices = buffer(m.vertices, m.vertex_count * scene::vertex_stride);
        auto indices = buffer(m.indices, m.index_count * sizeof(std::uint32_t));
        scene::configure_mesh(arrays[i], vertices, indices);
    }
    std::array<GLuint, scene::draws.size()> uniforms{};
    for (size_t i = 0; i < uniforms.size(); ++i)
        uniforms[i] = buffer(scene::draws[i].uniform, scene::uniform_bytes);

    GLuint fbo;
    glGenFramebuffers(1, &fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    auto raster = attach(scene::raster_width, scene::raster_height);
    scene::begin();
    for (size_t i = 0; i < uniforms.size(); ++i) {
        const auto &d = scene::draws[i];
        scene::encode_draw(d, programs[d.program], arrays[d.mesh], uniforms[i], images);
    }
    if (scene::needs_resolve) {
        attach(scene::width, scene::height);
        GLuint empty;
        glGenVertexArrays(1, &empty);
        scene::encode_resolve(linkProgram(scene::resolve_program), empty, raster[0], raster[1]);
    }

    Bytes pixels(size_t(scene::width) * scene::height * 4);
    glReadPixels(0, 0, scene::width, scene::height, GL_RGBA, GL_UNSIGNED_BYTE, pixels.data());
    if (glGetError() != GL_NO_ERROR)
        throw std::runtime_error("OpenGL draw failed");
    savePNG(png, scene::width, scene::height, pixels);
    if (rawDepth) {
        auto depth = [NSMutableData dataWithLength:pixels.size()];
        glReadPixels(0, 0, scene::width, scene::height, GL_DEPTH_COMPONENT, GL_FLOAT, depth.mutableBytes);
        createParents(rawDepth);
        if (glGetError() != GL_NO_ERROR || ![depth writeToFile:rawDepth atomically:YES])
            throw std::runtime_error("Cannot save depth");
    }
    std::cout << scene::width << " x " << scene::height << ", " << scene::draws.size() << " draws\n";
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc < 3 || argc > 4) {
            std::cerr << "Usage: compiled-scene-gl ASSETS OUTPUT.png [DEPTH.f32]\n";
            return 2;
        }
        try {
            draw(@(argv[1]), @(argv[2]), argc == 4 ? @(argv[3]) : nil);
        } catch (const std::exception &e) {
            std::cerr << e.what() << '\n';
            return 1;
        }
    }
}
