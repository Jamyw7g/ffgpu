// Cook–Torrance, GGX distribution and Schlick visibility/Fresnel.
fn fresnel(f0: vec3f, cosine: f32) -> vec3f {
    let t = clamp(1.0 - cosine, 0.0, 1.0);
    return f0 + (vec3f(1.0) - f0) * (t*t*t*t*t);
}

fn illuminate(p: vec3f, n: vec3f, v: vec3f, albedo: vec3f,
              metallic: f32, roughness: f32, ao: f32, emission: vec3f) -> vec3f {
    let pi = 3.14159265;
    let r = clamp(roughness, 0.09, 1.0);
    let a2 = r*r*r*r;
    let k = (r+1.0)*(r+1.0)*0.125;
    let nv = clamp(dot(n,v), 0.0001, 1.0);
    let f0 = mix(vec3f(0.04), albedo, metallic);
    let diffuse = albedo * (1.0-metallic);
    let sky = 0.8 + 0.2*n.y;
    let env = 0.8 + 0.6*reflect(-v,n).y*(1.0-r);
    let ambient = cfg.ambient.rgb * ao * (diffuse*sky + fresnel(f0,nv)*env);
    var result = emission + ambient;
    /*lights*/
    return encode_rgb(result);
}

