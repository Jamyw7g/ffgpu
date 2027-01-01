@group(0) @binding($S) var tex$S: texture_2d<f32>;

fn premul$S(p: vec2i) -> vec4f {
    let c = textureLoad(tex$S, p, 0);
    return vec4f(c.rgb * c.a, c.a);
}

fn linear$S(uv: vec2f) -> vec4f {
    let size = $SIZE;
    let upper = size - vec2i(1);
    let p = clamp(uv * vec2f(size) - vec2f(0.5), vec2f(0.0), vec2f(upper));
    let lo = vec2i(p);
    let hi = min(lo + vec2i(1), upper);
    let f = fract(p);
    let a = premul$S(lo);
    let b = premul$S(vec2i(hi.x, lo.y));
    let c = premul$S(vec2i(lo.x, hi.y));
    let d = premul$S(hi);
    let top = a + (b - a) * f.x;
    let bottom = c + (d - c) * f.x;
    let rgba = top + (bottom - top) * f.y;
    return vec4f(rgba.rgb / max(rgba.a, 1e-8), rgba.a);
}
