// A single-sample render pass downsamples both attachments at pixel centers.
// Use the nearest written depth, never an interpolated depth across silhouettes.
@group(0) @binding(0) var high_color: texture_2d<f32>;
@group(0) @binding(1) var high_depth: $DEPTH_TYPE;

struct Resolved {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn main(@builtin(position) pos: vec4f) -> Resolved {
    let origin = vec2i(pos.xy) * $GRID;
    var total = vec4f(0.0);
    var depth = 1.0;
    for (var y = 0; y < $GRID; y++) {
        for (var x = 0; x < $GRID; x++) {
            let p = origin + vec2i(x, y);
            let c = round(textureLoad(high_color, p, 0) * 255.0);
            total += vec4f(c.rgb * c.a, c.a);
            depth = min(depth, textureLoad(high_depth, p, 0)$DEPTH_CHANNEL);
        }
    }
    let rgb = total.rgb / max(total.a, 1.0);
    let a = total.a / ($GRID.0 * $GRID.0);
    return Resolved(floor(vec4f(rgb, a) + 0.5) / 255.0, depth);
}
