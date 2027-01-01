// Evaluate the same graph in output-pixel space. Average premultiplied color
// so uncovered samples cannot tint partially covered pixels.
@fragment
fn main(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let origin = floor(pos.xy);
    var sum = vec4f(0.0);
    for (var y = 0; y < $GRID; y++) {
        for (var x = 0; x < $GRID; x++) {
            let offset = (vec2f(f32(x), f32(y)) + 0.5) / $GRID.0;
            let c = saturate(shade_pixel(origin + offset));
            sum += vec4f(c.rgb * c.a, c.a);
        }
    }
    return vec4f(sum.rgb / max(sum.a, 1e-8), sum.a / ($GRID.0 * $GRID.0));
}
