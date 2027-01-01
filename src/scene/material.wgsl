fn decode_rgb(c: vec3f) -> vec3f {
    let hi = pow(max((c + vec3f(0.055)) / 1.055, vec3f(0.0)), vec3f(2.4));
    return select(hi, c / 12.92, c <= vec3f(0.04045));
}

fn encode_rgb(c: vec3f) -> vec3f {
    let hi = 1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - vec3f(0.055);
    let encoded = select(hi, c * 12.92, c <= vec3f(0.0031308));
    return select(encoded, c, c == vec3f(1.0));
}

