// OpenGL implementation for the standalone package host.
#pragma once
#include "cgl.hpp"
#include "package.hpp"

// The temporary context owns all GL objects. In a persistent context,
// keep the programs, VAOs and textures alive between frames, then delete them.
static GLuint glProgram(NSString *dir, Dict vertex, Dict fragment) {
    GLuint program = glCreateProgram();
    for (unsigned i : {0, 1}) {
        Dict item = i ? fragment : vertex;
        NSData *data = file(dir, item[@"file"]);
        const char *src = (const char *)data.bytes;
        GLint len = (GLint)data.length;
        GLuint stage = glCreateShader(i ? GL_FRAGMENT_SHADER : GL_VERTEX_SHADER);
        glShaderSource(stage, 1, &src, &len);
        glCompileShader(stage);
        GLint ok = 0;
        glGetShaderiv(stage, GL_COMPILE_STATUS, &ok);
        if (!ok) {
            char why[8192]{};
            glGetShaderInfoLog(stage, sizeof(why), nullptr, why);
            throw std::runtime_error(why);
        }
        glAttachShader(program, stage);
        glDeleteShader(stage);
    }
    glLinkProgram(program);
    GLint ok = 0;
    glGetProgramiv(program, GL_LINK_STATUS, &ok);
    if (!ok) {
        char why[8192]{};
        glGetProgramInfoLog(program, sizeof(why), nullptr, why);
        throw std::runtime_error(why);
    }
    return program;
}

static inline Bytes glPicture(const PicturePackage &f) {
    GLContext context;
    GLuint program = glProgram(f.dir, f.code(0, @"opengl"), f.code(1, @"opengl"));
    glUseProgram(program);
    auto texture = [](unsigned w, unsigned h, const void *data) {
        GLuint tex;
        glGenTextures(1, &tex);
        glBindTexture(GL_TEXTURE_2D, tex);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, data);
        return tex;
    };
    GLuint fbo, vao;
    glGenVertexArrays(1, &vao);
    glBindVertexArray(vao);
    glGenFramebuffers(1, &fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    auto target = texture(f.width, f.height, nullptr);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, target, 0);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
        throw std::runtime_error("Incomplete framebuffer");
    Dict samplers = f.code(1, @"opengl")[@"samplers"];
    unsigned i = 0;
    for (Dict img in f.images) {
        unsigned unit = f.binding(i++);
        NSString *uniform = samplers[@(unit).stringValue];
        GLint location = glGetUniformLocation(program, uniform.UTF8String);
        if (location < 0)
            throw std::runtime_error("Missing sampler");
        glActiveTexture(GL_TEXTURE0 + unit);
        texture([img[@"width"] unsignedIntValue], [img[@"height"] unsignedIntValue], [img[@"rgba"] bytes]);
        glUniform1i(location, unit);
    }
    glDisable(GL_DITHER);
    glViewport(0, 0, f.width, f.height);
    glDrawArrays(GL_TRIANGLES, 0, 3);
    std::vector<uint8_t> rgba(f.width * f.height * 4);
    glReadPixels(0, 0, f.width, f.height, GL_RGBA, GL_UNSIGNED_BYTE, rgba.data());
    if (glGetError() != GL_NO_ERROR)
        throw std::runtime_error("OpenGL draw failed");
    return rgba;
}

static inline Frame glScene(const ScenePackage &s) {
    GLContext context;
    auto texture = [](unsigned w, unsigned h, const void *bytes, bool depth = false) {
        GLuint tex;
        glGenTextures(1, &tex);
        glBindTexture(GL_TEXTURE_2D, tex);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        glTexImage2D(GL_TEXTURE_2D, 0, depth ? GL_DEPTH_COMPONENT32F : GL_RGBA8, w, h, 0,
                     depth ? GL_DEPTH_COMPONENT : GL_RGBA, depth ? GL_FLOAT : GL_UNSIGNED_BYTE, bytes);
        return tex;
    };
    auto buffer = [&](GLenum kind, NSString *filename) {
        GLuint buf;
        NSData *data = s.assets[filename];
        glGenBuffers(1, &buf);
        glBindBuffer(kind, buf);
        glBufferData(kind, data.length, data.bytes, GL_STATIC_DRAW);
        return buf;
    };
    GLuint fbo;
    glGenFramebuffers(1, &fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    const GLuint high[] = {texture(s.rasterWidth, s.rasterHeight, nullptr),
                           texture(s.rasterWidth, s.rasterHeight, nullptr, true)};
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, high[0], 0);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, high[1], 0);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
        throw std::runtime_error("Bad framebuffer");
    std::vector<GLuint> textures;
    for (Dict t in s.textures)
        textures.push_back(texture(number(t[@"width"]), number(t[@"height"]), s.assets[t[@"file"]].bytes));
    glBindTexture(GL_TEXTURE_2D, 0);
    glDisable(GL_DITHER);
    glViewport(0, 0, s.rasterWidth, s.rasterHeight);
    glClearColor(s.clear[0], s.clear[1], s.clear[2], s.clear[3]);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    if (s.test)
        glEnable(GL_DEPTH_TEST);
    glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
    std::vector<GLuint> programs([s.spec[@"programs"] count]);
    std::vector<GLuint> vaos(s.meshes.count);
    for (Dict d in s.draws) {
        GLuint &program = programs.at(number(d[@"program"]));
        if (!program) {
            program = glProgram(s.dir, s.code(d, 0, @"opengl"), s.code(d, 1, @"opengl"));
            // Linker-assigned block indices may differ across stages and drivers.
            GLint blocks = 0;
            glGetProgramiv(program, GL_ACTIVE_UNIFORM_BLOCKS, &blocks);
            for (int i = 0; i < blocks; ++i)
                glUniformBlockBinding(program, i, 0);
        }
        glUseProgram(program);
        glBindBufferBase(GL_UNIFORM_BUFFER, 0, buffer(GL_UNIFORM_BUFFER, d[@"uniform"]));
        Dict m = s.meshes[number(d[@"mesh"])];
        GLuint &vao = vaos.at(number(d[@"mesh"]));
        if (!vao) {
            glGenVertexArrays(1, &vao);
            glBindVertexArray(vao);
            buffer(GL_ARRAY_BUFFER, m[@"vertices"]);
            buffer(GL_ELEMENT_ARRAY_BUFFER, m[@"indices"]);
            int sizes[] = {3, 3, 2, 4, 4};
            size_t offsets[] = {0, 12, 24, 32, 48};
            for (int i = 0; i < 5; ++i) {
                glEnableVertexAttribArray(i);
                glVertexAttribPointer(i, sizes[i], GL_FLOAT, GL_FALSE, 64, (const void *)offsets[i]);
            }
        } else
            glBindVertexArray(vao);
        Dict units = s.code(d, 1, @"opengl")[@"samplers"];
        for (Dict t in d[@"textures"]) {
            unsigned unit = number(t[@"binding"]);
            NSString *uniform = units[@(unit).stringValue];
            glActiveTexture(GL_TEXTURE0 + unit);
            glBindTexture(GL_TEXTURE_2D, textures.at(number(t[@"texture"])));
            if (!uniform)
                throw std::runtime_error("Missing OpenGL sampler name");
            GLint location = glGetUniformLocation(program, uniform.UTF8String);
            if (location < 0)
                throw std::runtime_error("OpenGL sampler was not linked");
            glUniform1i(location, unit);
        }
        if ([d[@"blend"] boolValue])
            glEnable(GL_BLEND);
        else
            glDisable(GL_BLEND);
        glDepthMask([d[@"depth_write"] boolValue]);
        glDrawElements(GL_TRIANGLES, number(m[@"index_count"]), GL_UNSIGNED_INT, nullptr);
    }
    if (s.supersampled()) {
        // Reattach two single-sample outputs before reading the old textures.
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D,
                               texture(s.width, s.height, nullptr), 0);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D,
                               texture(s.width, s.height, nullptr, true), 0);
        if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
            throw std::runtime_error("Bad resolve framebuffer");
        Dict frag = s.resolveCode(1, @"opengl");
        GLuint program = glProgram(s.dir, s.resolveCode(0, @"opengl"), frag);
        glUseProgram(program);
        for (unsigned i : {0, 1}) {
            NSString *name = frag[@"samplers"][@(i).stringValue];
            if (!name)
                throw std::runtime_error("Missing resolve texture");
            glActiveTexture(GL_TEXTURE0 + i);
            glBindTexture(GL_TEXTURE_2D, high[i]);
            glUniform1i(glGetUniformLocation(program, name.UTF8String), i);
        }
        glDisable(GL_BLEND);
        glEnable(GL_DEPTH_TEST);
        glDepthMask(GL_TRUE);
        glDepthFunc(GL_ALWAYS);
        glViewport(0, 0, s.width, s.height);
        GLuint vao;
        glGenVertexArrays(1, &vao);
        glBindVertexArray(vao);
        glDrawArrays(GL_TRIANGLES, 0, 3);
    }
    std::vector<uint8_t> pixels(s.width * s.height * 4);
    std::vector<float> z(s.width * s.height);
    glReadPixels(0, 0, s.width, s.height, GL_RGBA, GL_UNSIGNED_BYTE, pixels.data());
    glReadPixels(0, 0, s.width, s.height, GL_DEPTH_COMPONENT, GL_FLOAT, z.data());
    if (glGetError() != GL_NO_ERROR)
        throw std::runtime_error("OpenGL error");
    return {std::move(pixels), std::move(z)};
}
