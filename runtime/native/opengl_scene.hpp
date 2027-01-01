using Images = std::array<GLuint, textures.size()>;
inline void configure_mesh(GLuint vao, GLuint vertices, GLuint indices) {
    glBindVertexArray(vao);
    glBindBuffer(GL_ARRAY_BUFFER, vertices);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, indices);
    for (const auto& a : attributes) {
        glEnableVertexAttribArray(a.location);
        glVertexAttribPointer(a.location, a.components, GL_FLOAT, GL_FALSE, vertex_stride,
                              reinterpret_cast<const void*>(static_cast<std::uintptr_t>(a.offset)));
    }
}
// Invoke after binding a fresh raster FBO. Clear color and depth once per frame.
inline void begin() {
    glDisable(GL_CULL_FACE);
    glDisable(GL_DITHER);
    glViewport(0, 0, raster_width, raster_height);
    glClearColor(clear_color[0], clear_color[1], clear_color[2], clear_color[3]);
    glDepthMask(GL_TRUE);
    glClearDepth(1.);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    glDepthFunc(GL_LESS);
    if (depth_test) glEnable(GL_DEPTH_TEST);
    else glDisable(GL_DEPTH_TEST);
    glBlendEquation(GL_FUNC_ADD);
    glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
}
inline void encode_draw(const Draw& draw, GLuint program, GLuint vao, GLuint uniforms, const Images& images) {
    glUseProgram(program);
    glBindVertexArray(vao);
    glBindBufferBase(GL_UNIFORM_BUFFER, 0, uniforms);
    if (draw.blend) glEnable(GL_BLEND);
    else glDisable(GL_BLEND);
    glDepthMask(draw.depth_write ? GL_TRUE : GL_FALSE);
    for (std::size_t i = 0; i < draw.textures.size(); ++i) {
        const auto index = draw.textures[i];
        if (index >= 0) bind_texture(program, static_cast<unsigned>(i+1), images[index], programs[draw.program]);
    }
    glDrawElements(GL_TRIANGLES, meshes[draw.mesh].index_count, GL_UNSIGNED_INT, nullptr);
}
