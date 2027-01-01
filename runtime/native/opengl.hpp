inline GLuint make_shader(GLenum type, const Shader& shader) {
    GLuint handle = glCreateShader(type);
    if (!handle) return 0;
    const auto source = shader.text();
    const GLint n = static_cast<GLint>(shader.bytes);
    glShaderSource(handle, 1, &source, &n);
    glCompileShader(handle);
    GLint ok = GL_FALSE;
    glGetShaderiv(handle, GL_COMPILE_STATUS, &ok);
    if (ok) return handle;
    glDeleteShader(handle);
    return 0;
}
inline GLuint link_stages(GLuint a, GLuint b = 0) {
    GLuint p = glCreateProgram();
    if (p && a) glAttachShader(p, a);
    if (p && b) glAttachShader(p, b);
    if (a) glDeleteShader(a);
    if (b) glDeleteShader(b);
    if (!p) return 0;
    glLinkProgram(p);
    GLint ok = GL_FALSE;
    glGetProgramiv(p, GL_LINK_STATUS, &ok);
    if (ok) return p;
    glDeleteProgram(p);
    return 0;
}
