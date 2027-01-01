struct Settings {
    model: mat4x4f,
    normals: mat4x4f,
    vp: mat4x4f,
    eye_time: vec4f,
    albedo: vec4f,
    surface: vec4f,
    glow: vec4f,
    ambient: vec4f,
    lights: array<vec4f, 8>,
    radiance: array<vec4f, 8>,
    camera: vec4f,
    extra: vec4f,
}
@group(0) @binding(0) var<uniform> cfg: Settings;

struct RasterData {
    @builtin(position) clip: vec4f,
    @location(0) local_pos: vec3f,
    @location(1) world_pos: vec3f,
    @location(2) world_n: vec3f,
    @location(3) tex_coord: vec2f,
    @location(4) tint: vec4f,
    @location(5) tangent: vec4f,
    @location(6) custom_data: vec4f,
}

fn unit3(v: vec3f) -> vec3f {
    return v * inverseSqrt(max(dot(v, v), 1e-16));
}

