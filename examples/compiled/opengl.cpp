// Build gradient.ff with -t opengl --cpp gradient.
// Existing applications can use their own OpenGL loader and context instead of CGL.
#include "../native/cgl.hpp"
#include "gradient.opengl.hpp"
#include <cstdio>

namespace picture = ff_gradient::opengl;

int main() try {
    GLContext context;
    auto program = picture::make_program(picture::picture);
    if (!program)
        throw std::runtime_error("Cannot link the image program");
    GLuint color, fbo, empty;
    glGenTextures(1, &color);
    glBindTexture(GL_TEXTURE_2D, color);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, picture::width, picture::height, 0, GL_RGBA, GL_UNSIGNED_BYTE,
                 nullptr);
    glGenFramebuffers(1, &fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, color, 0);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
        throw std::runtime_error("Incomplete framebuffer");
    glGenVertexArrays(1, &empty);
    picture::encode(program, empty, {});

    unsigned char pixel[4]{};
    glReadPixels(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, pixel);
    if (glGetError() != GL_NO_ERROR)
        throw std::runtime_error("OpenGL draw failed");
    std::printf("%u x %u, first pixel %u %u %u %u\n", picture::width, picture::height, pixel[0], pixel[1],
                pixel[2], pixel[3]);
    glDeleteProgram(program);
    glDeleteVertexArrays(1, &empty);
    glDeleteFramebuffers(1, &fbo);
    glDeleteTextures(1, &color);
    return 0;
} catch (const std::exception &e) {
    std::fprintf(stderr, "%s\n", e.what());
    return 1;
}
