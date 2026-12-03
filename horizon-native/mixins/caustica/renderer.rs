// SPDX-License-Identifier: LGPL-3.0-or-later
// Native renderer prototype: no readback, no external process, no game injection at runtime.
use super::{SectionKey, SectionMesh, native_render::WorldDrawn};
use std::{collections::HashMap, sync::{Mutex, OnceLock}};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;
const MAX_VERTICES: usize = 1_500_000;
const CACHE_VERTICES: usize = 8_000_000;

pub(crate) fn enabled() -> bool { std::env::var("CAUSTICA_ENABLED").as_deref() != Ok("0") }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex { position: [f32;3], tint: u32 }
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    inv_view_proj: [f32;16], width: u32, height: u32, spp: u32, bounces: u32,
    tan_half_fov: f32, aspect: f32, pad: [f32;2], camera: [f32;4],
}
#[derive(Default)]
struct Cache {
    sections: HashMap<SectionKey,Vec<Vertex>>,
    count: usize,
    revision: u64,
    min_y: i32,
    gpu: Option<Gpu>,
    warned: bool,
}
struct Geometry { vertex: wgpu::Buffer, _blas: wgpu::Blas, tlas: wgpu::Tlas, anchor: [i32;3], revision: u64 }
struct Gpu {
    device: wgpu::Device, format: wgpu::TextureFormat,
    trace: wgpu::ComputePipeline, present: wgpu::RenderPipeline,
    uniform: wgpu::Buffer, pixels: wgpu::Buffer, size: [u32;2],
    geometry: Option<Geometry>,
}
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
fn cache() -> &'static Mutex<Cache> { CACHE.get_or_init(||Mutex::new(Cache::default())) }

pub(crate) fn upload(key: SectionKey, min_y: i32, mesh: &SectionMesh) {
    if !enabled() { return; }
    let Ok(mut c) = cache().lock() else { return; };
    if c.min_y != min_y { c.sections.clear(); c.count=0; c.min_y=min_y; }
    if let Some(old)=c.sections.remove(&key) { c.count-=old.len(); }
    c.revision=c.revision.wrapping_add(1);
    // Section-local vertices stay compact and preserve precision. Cutout, water and
    // non-opaque geometry deliberately deferred until atlas/material binding exists.
    let n=mesh.solid.len();
    if n==0 || n%4!=0 || c.count.saturating_add(n)>CACHE_VERTICES { return; }
    let v=mesh.solid.iter().map(|v|Vertex{position:v.pos,tint:v.color}).collect::<Vec<_>>();
    c.count+=v.len(); c.sections.insert(key,v);
}
pub(crate) fn remove(columns: &[(i32,i32)]) {
    if columns.is_empty() {return;}
    let Ok(mut c)=cache().lock() else{return;};
    let gone: std::collections::HashSet<_>=columns.iter().copied().collect();
    c.sections.retain(|&(x,_,z),_|!gone.contains(&(x,z)));
    c.count=c.sections.values().map(Vec::len).sum();
    c.revision=c.revision.wrapping_add(1);
}
pub(crate) fn clear() {
    if let Ok(mut c)=cache().lock() { c.sections.clear(); c.count=0; c.revision=c.revision.wrapping_add(1); c.gpu=None; }
}
fn anchor(camera: glam::DVec3) -> [i32;3] { camera.to_array().map(|v|(v/16.).floor() as i32) }
fn vertices(c:&Cache,a:[i32;3],max:usize)->Vec<Vertex>{
    let mut keys=c.sections.keys().copied().filter(|&(x,y,z)| {
        let sy=i64::from(y)+i64::from(c.min_y/16);
        (i64::from(x)-i64::from(a[0])).abs()<=4 && (sy-i64::from(a[1])).abs()<=4 && (i64::from(z)-i64::from(a[2])).abs()<=4
    }).collect::<Vec<_>>();
    keys.sort_by_key(|&(x,y,z)| {
        let dx=i64::from(x)-i64::from(a[0]); let dy=i64::from(y)+i64::from(c.min_y/16)-i64::from(a[1]); let dz=i64::from(z)-i64::from(a[2]); (dx*dx+dy*dy+dz*dz,x,y,z)
    });
    let mut out=Vec::new();
    for k in keys {
        let o=[(i64::from(k.0)-i64::from(a[0])) as f32*16.,
          (i64::from(k.1)-i64::from(a[1])) as f32*16.+c.min_y as f32,
          (i64::from(k.2)-i64::from(a[2])) as f32*16.];
        for q in c.sections[&k].chunks_exact(4) {
            if out.len()+6>max {return out;}
            if q.iter().any(|v|v.position.iter().any(|p|!p.is_finite())) {continue;}
            for i in [0,1,2,0,2,3] {
                let mut v=q[i]; for j in 0..3 {v.position[j]+=o[j];} out.push(v);
            }
        }
    }
    out
}
fn geometry(device:&wgpu::Device,enc:&mut wgpu::CommandEncoder,c:&Cache,a:[i32;3])->Option<Geometry>{
    let l=device.limits();
    let max=MAX_VERTICES.min((l.max_storage_buffer_binding_size as usize)/16)
        .min((l.max_buffer_size/16) as usize).min((l.max_blas_primitive_count as usize).saturating_mul(3));
    let v=vertices(c,a,max);
    if v.is_empty(){return None;}
    let vertex=device.create_buffer_init(&wgpu::util::BufferInitDescriptor{
        label:Some("Caustica terrain"), contents:bytemuck::cast_slice(&v),
        usage:wgpu::BufferUsages::STORAGE|wgpu::BufferUsages::BLAS_INPUT,
    });
    let size=wgpu::BlasTriangleGeometrySizeDescriptor{vertex_format:wgpu::VertexFormat::Float32x3,vertex_count:v.len() as u32,index_format:None,index_count:None,flags:wgpu::AccelerationStructureGeometryFlags::OPAQUE};
    let blas=device.create_blas(&wgpu::CreateBlasDescriptor{label:Some("Caustica BLAS"),flags:wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,update_mode:wgpu::AccelerationStructureUpdateMode::Build},
        wgpu::BlasGeometrySizeDescriptors::Triangles{descriptors:vec![size.clone()]});
    let mut tlas=device.create_tlas(&wgpu::CreateTlasDescriptor{label:Some("Caustica TLAS"),flags:wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,update_mode:wgpu::AccelerationStructureUpdateMode::Build,max_instances:1});
    tlas[0]=Some(wgpu::TlasInstance::new(&blas,[1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.],0,255));
    let build=wgpu::BlasBuildEntry{blas:&blas,geometry:wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry{size:&size,vertex_buffer:&vertex,first_vertex:0,vertex_stride:16,index_buffer:None,first_index:None,transform_buffer:None,transform_buffer_offset:None}])};
    enc.build_acceleration_structures(std::iter::once(&build),std::iter::once(&tlas));
    Some(Geometry{vertex,_blas:blas,tlas,anchor:a,revision:c.revision})
}
fn gpu(d:&wgpu::Device,format:wgpu::TextureFormat,size:[u32;2])->Gpu{
    let shader=d.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("Caustica RT"),source:wgpu::ShaderSource::Wgsl(TRACE.into())});
    let trace=d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor{label:Some("Caustica path trace"),layout:None,module:&shader,entry_point:Some("main"),compilation_options:Default::default(),cache:None});
    let shader=d.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("Caustica presentation"),source:wgpu::ShaderSource::Wgsl(PRESENT.into())});
    let present=d.create_render_pipeline(&wgpu::RenderPipelineDescriptor{label:Some("Caustica world composite"),layout:None,
        vertex:wgpu::VertexState{module:&shader,entry_point:Some("vs"),compilation_options:Default::default(),buffers:&[]},
        primitive:Default::default(),depth_stencil:None,multisample:Default::default(),
        fragment:Some(wgpu::FragmentState{module:&shader,entry_point:Some("fs"),compilation_options:Default::default(),targets:&[Some(format.into())]}),multiview_mask:None,cache:None});
    let uniform=d.create_buffer(&wgpu::BufferDescriptor{label:Some("Caustica camera"),size:std::mem::size_of::<Params>() as u64,usage:wgpu::BufferUsages::UNIFORM|wgpu::BufferUsages::COPY_DST,mapped_at_creation:false});
    let pixels=d.create_buffer(&wgpu::BufferDescriptor{label:Some("Caustica radiance"),size:u64::from(size[0])*u64::from(size[1])*4,usage:wgpu::BufferUsages::STORAGE,mapped_at_creation:false});
    Gpu{device:d.clone(),format,trace,present,uniform,pixels,size,geometry:None}
}
pub(crate) fn draw(w:&mut WorldDrawn<'_>){
    if !enabled(){return;}
    let Ok(mut c)=cache().lock() else{return;};
    if !w.device.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY){
        if !c.warned {log::warn!("Caustica: hardware ray queries unavailable; retaining Horizon raster renderer");c.warned=true;}
        return;
    }
    if w.size.contains(&0) || c.sections.is_empty(){return;}
    // Conservative internal resolution for the initial real-time slice, bilinear presentation.
    let size=[w.size[0].div_ceil(2).min(960),w.size[1].div_ceil(2).min(540)];
    let mut g=match c.gpu.take(){
        Some(g) if g.device==*w.device && g.format==w.color_format && g.size==size=>g,
        _=>gpu(w.device,w.color_format,size),
    };
    let a=anchor(w.camera);
    if g.geometry.as_ref().is_none_or(|s|s.anchor!=a||s.revision!=c.revision){
        g.geometry=geometry(w.device,w.encoder,&c,a);
    }
    if let Some(s)=&g.geometry{
        let p=w.camera.to_array();
        let inv=w.view_proj.inverse();
        if !inv.is_finite(){c.gpu=Some(g);return;}
        let params=Params{inv_view_proj:inv.to_cols_array(),width:size[0],height:size[1],spp:1,bounces:2,tan_half_fov:0.,aspect:0.,pad:[0.;2],
            camera:[(p[0]-f64::from(a[0])*16.) as f32,(p[1]-f64::from(a[1])*16.) as f32,(p[2]-f64::from(a[2])*16.) as f32,0.]};
        w.queue.write_buffer(&g.uniform,0,bytemuck::bytes_of(&params));
        let group=w.device.create_bind_group(&wgpu::BindGroupDescriptor{label:Some("Caustica ray bindings"),layout:&g.trace.get_bind_group_layout(0),entries:&[
            wgpu::BindGroupEntry{binding:0,resource:s.tlas.as_binding()},
            wgpu::BindGroupEntry{binding:1,resource:s.vertex.as_entire_binding()},
            wgpu::BindGroupEntry{binding:2,resource:g.uniform.as_entire_binding()},
            wgpu::BindGroupEntry{binding:3,resource:g.pixels.as_entire_binding()},
        ]});
        {let mut pass=w.encoder.begin_compute_pass(&Default::default());pass.set_pipeline(&g.trace);pass.set_bind_group(0,&group,&[]);pass.dispatch_workgroups(size[0].div_ceil(8),size[1].div_ceil(8),1);}
        let group=w.device.create_bind_group(&wgpu::BindGroupDescriptor{label:Some("Caustica composite bindings"),layout:&g.present.get_bind_group_layout(0),entries:&[
            wgpu::BindGroupEntry{binding:0,resource:g.pixels.as_entire_binding()},
            wgpu::BindGroupEntry{binding:1,resource:g.uniform.as_entire_binding()},
        ]});
        {let mut pass=w.encoder.begin_render_pass(&wgpu::RenderPassDescriptor{label:Some("Caustica before HUD"),
            color_attachments:&[Some(wgpu::RenderPassColorAttachment{view:w.color_view,resolve_target:None,depth_slice:None,ops:wgpu::Operations{load:wgpu::LoadOp::Load,store:wgpu::StoreOp::Store}})],..Default::default()});
            pass.set_pipeline(&g.present);pass.set_bind_group(0,&group,&[]);pass.draw(0..3,0..1);}
    }
    c.gpu=Some(g);
}
const TRACE:&str=r#"// SPDX-License-Identifier: LGPL-3.0-or-later
// PCG and cosine-weighted Lambertian continuation adapted from shaders/world/math.slang.
// Minimal diffuse integrator for the capture prototype, not the full Caustica shader.
enable wgpu_ray_query;
struct Vertex { position: vec3<f32>, tint: u32 }
struct Params { inv_view_proj: mat4x4<f32>, width: u32, height: u32, spp: u32, bounces: u32, tan_half_fov: f32, aspect: f32, pad: vec2<f32>, camera: vec4<f32> }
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
    var origin = params.camera.xyz;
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
        let xy = (uv*2.0-1.0)*vec2<f32>(1.0,-1.0);
        let near_h = params.inv_view_proj*vec4<f32>(xy,1.0,1.0);
        let far_h = params.inv_view_proj*vec4<f32>(xy,0.0,1.0);
        let d = normalize(far_h.xyz*near_h.w-near_h.xyz*far_h.w);
        sum += trace(d,&state);
    }
    let hdr = sum/f32(params.spp);
    let rgb = vec3<u32>(clamp(hdr/(1.0+hdr),vec3<f32>(0.0),vec3<f32>(1.0))*255.0+0.5);
    pixels[idx] = rgb.x | (rgb.y<<8u) | (rgb.z<<16u);
}
"#;
const PRESENT:&str=r#"struct Params { inv_view_proj: mat4x4<f32>, width: u32, height: u32, spp: u32, bounces: u32, tan_half_fov: f32, aspect: f32, pad: vec2<f32>, camera: vec4<f32> }
@group(0) @binding(0) var<storage, read> pixels: array<u32>;
@group(0) @binding(1) var<uniform> params: Params;
struct V { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var v: V; v.position = vec4<f32>(p*vec2<f32>(2.0,-2.0)+vec2<f32>(-1.0,1.0),0.0,1.0); v.uv = p; return v;
}
fn texel(p: vec2<i32>) -> vec3<f32> {
    let q = clamp(p,vec2<i32>(0),vec2<i32>(i32(params.width)-1,i32(params.height)-1));
    let c = pixels[u32(q.y)*params.width+u32(q.x)];
    return vec3<f32>(f32(c&255u),f32((c>>8u)&255u),f32((c>>16u)&255u))/255.0;
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    let p = v.uv*vec2<f32>(f32(params.width),f32(params.height))-0.5;
    let q = vec2<i32>(floor(p)); let f = fract(p);
    let c = mix(mix(texel(q),texel(q+vec2<i32>(1,0)),f.x),mix(texel(q+vec2<i32>(0,1)),texel(q+vec2<i32>(1,1)),f.x),f.y);
    return vec4<f32>(c,1.0);
}"#;
