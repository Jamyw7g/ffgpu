// The caller binds an output-size FBO before resolving.
inline void encode_resolve(GLuint program, GLuint empty_vao, GLuint color, GLuint depth) {
    glUseProgram(program);
    glBindVertexArray(empty_vao);
    glDisable(GL_BLEND);
    glEnable(GL_DEPTH_TEST);
    glDepthMask(GL_TRUE);
    glDepthFunc(GL_ALWAYS);
    glViewport(0, 0, width, height);
    bind_texture(program, 0, color, resolve_program);
    bind_texture(program, 1, depth, resolve_program);
    glDrawArrays(GL_TRIANGLES, 0, 3);
}
