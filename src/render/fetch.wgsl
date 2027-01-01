fn fetch$S(p: vec2f) -> vec4f {
    let size = vec2i(textureDimensions(tex$S, 0));
    let dst = vec2i($W, $H);
    if all(size == dst) {
        return textureLoad(tex$S, vec2i(p), 0);
    }
    return linear$S(p / vec2f(dst));
}
