// Temporary offscreen macOS OpenGL context. Omit this helper in a windowed application.
#pragma once
#define GL_SILENCE_DEPRECATION
#include <OpenGL/OpenGL.h>
#include <OpenGL/gl3.h>
#include <stdexcept>

struct GLContext {
    CGLContextObj context = nullptr, previous = CGLGetCurrentContext();
    GLContext() {
        CGLPixelFormatAttribute attrs[] = {kCGLPFAOpenGLProfile,
                                           (CGLPixelFormatAttribute)kCGLOGLPVersion_GL4_Core,
                                           kCGLPFAAllowOfflineRenderers, (CGLPixelFormatAttribute)0};
        CGLPixelFormatObj format = nullptr;
        GLint count = 0;
        if (CGLChoosePixelFormat(attrs, &format, &count) || count < 1) {
            if (format)
                CGLReleasePixelFormat(format);
            throw std::runtime_error("No OpenGL 4.1 core pixel format");
        }
        auto status = CGLCreateContext(format, nullptr, &context);
        CGLReleasePixelFormat(format);
        if (previous)
            CGLRetainContext(previous);
        if (status || CGLSetCurrentContext(context)) {
            if (previous)
                CGLReleaseContext(previous);
            if (context)
                CGLReleaseContext(context);
            throw std::runtime_error("No OpenGL 4.1 core context");
        }
    }
    ~GLContext() {
        CGLSetCurrentContext(previous);
        if (previous)
            CGLReleaseContext(previous);
        CGLReleaseContext(context);
    }
    GLContext(const GLContext &) = delete;
    GLContext &operator=(const GLContext &) = delete;
};
