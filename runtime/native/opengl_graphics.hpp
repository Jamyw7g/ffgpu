inline GLuint make_program(const Pair& pair) {
    GLuint vs = make_shader(GL_VERTEX_SHADER, pair.vertex);
    if (!vs) return 0;
    GLuint fs = make_shader(GL_FRAGMENT_SHADER, pair.fragment);
    if (!fs) {
        glDeleteShader(vs);
        return 0;
    }
    const GLuint p = link_stages(vs, fs);
    if (!p) return 0;
    GLint blocks = 0;
    glGetProgramiv(p, GL_ACTIVE_UNIFORM_BLOCKS, &blocks);
    for (GLint i = 0; i < blocks; ++i) glUniformBlockBinding(p, i, 0);
    return p;
}
inline void bind_texture(GLuint p, unsigned binding, GLuint texture, const Pair& pair) {
    const auto name = pair.samplers[binding];
    if (!name) return;
    glActiveTexture(GL_TEXTURE0 + binding);
    glBindTexture(GL_TEXTURE_2D, texture);
    glUniform1i(glGetUniformLocation(p, name), static_cast<GLint>(binding));
}
