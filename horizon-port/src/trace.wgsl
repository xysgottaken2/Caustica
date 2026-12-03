// SPDX-License-Identifier: LGPL-3.0-or-later
// PCG and cosine-weighted Lambertian continuation adapted from shaders/world/math.slang.
// Minimal diffuse integrator for the capture prototype, not the full Caustica shader.
enable wgpu_ray_query;
struct Vertex { position: vec3<f32>, tint: u32 }
struct Params { inv_view: mat4x4<f32>, width: u32, height: u32, spp: u32, bounces: u32, tan_half_fov: f32, aspect: f32, pad: vec2<f32> }
@group(0) @binding(0) var scene: acceleration_structure;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var<storage, read_write> pixels: array<u32>;

fn rnd(state: ptr<function, u32>) -> f32 {
    *state = *state * 747796405u + 2891336453u;
    let w = ((*state >> ((*state >> 28u) + 4u)) ^ *state) * 277803737u;
    return f32(((w >> 22u) ^ w) >> 8u) / 16777216.0;
}
fn cosine(n: vec3<f32>, state: ptr<function,u32>) -> vec3<f32> {
    let u = rnd(state);
    let phi = 6.2831853 * rnd(state);
    let axis = select(vec3<f32>(1,0,0), vec3<f32>(0,1,0), abs(n.x) > 0.9);
    let t = normalize(cross(axis,n));
    let b = cross(n,t);
    return normalize(t * sqrt(u) * cos(phi) + b * sqrt(u) * sin(phi) + n * sqrt(1.0-u));
}
fn sky(d: vec3<f32>) -> vec3<f32> {
    return mix(vec3<f32>(0.65,0.74,0.85), vec3<f32>(0.16,0.38,0.8), clamp(d.y,0.0,1.0));
}
fn tint(c: u32) -> vec3<f32> {
    let rgb = vec3<f32>(f32(c & 255u), f32((c >> 8u) & 255u), f32((c >> 16u) & 255u))/255.0;
    // Horizon's vertex tint contains baked face shade; not true PBR albedo.
    return clamp(pow(rgb,vec3<f32>(2.2)),vec3<f32>(0.04),vec3<f32>(0.85));
}
fn trace(direction: vec3<f32>, state: ptr<function,u32>) -> vec3<f32> {
    var origin = vec3<f32>(0);
    var d = direction;
    var throughput = vec3<f32>(1);
    var light = vec3<f32>(0);
    let sun = normalize(vec3<f32>(0.55,0.8,0.25));
    for (var bounce=0u; bounce<params.bounces; bounce++) {
        var rq: ray_query;
        rayQueryInitialize(&rq,scene,RayDesc(0u,255u,0.002,192.0,origin,d));
        while(rayQueryProceed(&rq)) {}
        let hit = rayQueryGetCommittedIntersection(&rq);
        if hit.kind == RAY_QUERY_INTERSECTION_NONE {
            light += throughput * sky(d);
            break;
        }
        let base = hit.primitive_index*3u;
        let a = vertices[base];
        let b = vertices[base+1u];
        let c = vertices[base+2u];
        let cross_n = cross(b.position-a.position,c.position-a.position);
        if dot(cross_n,cross_n)<1e-12 { break; }
        var n = normalize(cross_n);
        if dot(n,d)>0.0 { n = -n; }
        let albedo = tint(a.tint)*(1.0-hit.barycentrics.x-hit.barycentrics.y)
            + tint(b.tint)*hit.barycentrics.x + tint(c.tint)*hit.barycentrics.y;
        let p = origin+d*hit.t;
        origin = p+n*0.003;
        let ndl = max(dot(n,sun),0.0);
        if ndl>0.0 {
            var shadow: ray_query;
            rayQueryInitialize(&shadow,scene,RayDesc(0u,255u,0.002,192.0,origin,sun));
            while(rayQueryProceed(&shadow)) {}
            if rayQueryGetCommittedIntersection(&shadow).kind == RAY_QUERY_INTERSECTION_NONE {
                light += throughput * albedo * ndl * vec3<f32>(1.5,1.3,1.05);
            }
        }
        throughput *= albedo;
        d = cosine(n,state);
    }
    return light;
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x>=params.width || id.y>=params.height { return; }
    let idx = id.y*params.width+id.x;
    var state = idx+1u;
    var sum = vec3<f32>(0);
    for(var s=0u; s<params.spp; s++) {
        let uv = (vec2<f32>(id.xy)+vec2<f32>(rnd(&state),rnd(&state)))/vec2<f32>(f32(params.width),f32(params.height));
        let xy = (uv*2.0-1.0)*vec2<f32>(params.aspect,-1.0)*params.tan_half_fov;
        let d = normalize((params.inv_view*vec4<f32>(xy,-1.0,0.0)).xyz);
        sum += trace(d,&state);
    }
    let hdr = sum/f32(params.spp);
    let rgb = vec3<u32>(pow(hdr/(1.0+hdr),vec3<f32>(1.0/2.2))*255.0+0.5);
    pixels[idx] = rgb.x | (rgb.y<<8u) | (rgb.z<<16u);
}
