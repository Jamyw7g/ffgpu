// OpenGL 4.3 or newer. Link each kernel once and reuse the resulting programs.
using Pipelines = std::array<GLuint, kernels.size()>;
using Buffers = std::array<GLuint, slot_bytes.size()>;
inline GLuint make_program(const Kernel& kernel) {
    GLuint shader = make_shader(GL_COMPUTE_SHADER, kernel.shader);
    return shader ? link_stages(shader) : 0;
}
inline void encode(const Pipelines& pipelines, const Buffers& buffers) {
    for (std::size_t i = 0; i < kernels.size(); ++i) {
        const auto& k = kernels[i];
        glUseProgram(pipelines[i]);
        for (std::size_t j = 0; j < k.binding_count; ++j) {
            const auto& b = k.bindings[j];
            glBindBufferRange(GL_SHADER_STORAGE_BUFFER, b.index, buffers[b.slot], 0,
                              static_cast<GLsizeiptr>(b.bytes));
        }
        glDispatchCompute(k.groups[0], k.groups[1], k.groups[2]);
        glMemoryBarrier(GL_SHADER_STORAGE_BARRIER_BIT | GL_BUFFER_UPDATE_BARRIER_BIT);
    }
}
