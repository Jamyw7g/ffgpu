fn lattice(i: u32, j: u32) -> f32 {
    let n = (i * 1597334677u) ^ (j * 3812015801u);
    let m = (n ^ (n >> 16u)) * 2246822519u;
    let k = (m ^ (m >> 13u)) * 3266489917u;
    return f32((k ^ (k >> 16u)) >> 8u) * (1.0 / 16777216.0);
}

fn noise2(x: f32, y: f32) -> f32 {
    let p = clamp(vec2f(x, y), vec2f(-16777216.0), vec2f(16777216.0));
    let q = floor(p);
    let ij = bitcast<vec2u>(vec2i(q));
    let f = p - q;
    let t = f * f * (vec2f(3.0) - 2.0 * f);
    let a = lattice(ij.x, ij.y);
    let b = lattice(ij.x + 1u, ij.y);
    let c = lattice(ij.x, ij.y + 1u);
    let d = lattice(ij.x + 1u, ij.y + 1u);
    let top = a + (b - a) * t.x;
    let bottom = c + (d - c) * t.x;
    return top + (bottom - top) * t.y;
}
