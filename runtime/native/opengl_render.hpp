using Images = std::array<GLuint, inputs.size()>;
inline void encode(GLuint program, GLuint empty_vao, const Images& images) {
    glUseProgram(program);
    glBindVertexArray(empty_vao);
    glDisable(GL_CULL_FACE);
    glDisable(GL_BLEND);
    glDisable(GL_DEPTH_TEST);
    glDisable(GL_DITHER);
    glViewport(0, 0, width, height);
    for (std::size_t i = 0; i < inputs.size(); ++i)
        bind_texture(program, inputs[i].binding, images[i], picture);
    glDrawArrays(GL_TRIANGLES, 0, 3);
}
