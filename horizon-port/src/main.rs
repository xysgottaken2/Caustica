// SPDX-License-Identifier: LGPL-3.0-or-later
mod capture;
use bytemuck::{Pod, Zeroable};
use std::{io::{BufWriter, Write}, fs::File, path::Path};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    inv_view: [f32; 16], width: u32, height: u32, spp: u32, bounces: u32,
    tan_half_fov: f32, aspect: f32, pad: [f32; 2],
}

fn main() -> capture::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 || !matches!(args[3].as_str(), "vulkan" | "dx12") {
        return Err("usage: caustica-horizon CAPTURE_DIR OUTPUT.ppm vulkan|dx12".into());
    }
    let (camera, vertices) = capture::load(Path::new(&args[1]))?;
    let backend = if args[3] == "vulkan" { wgpu::Backends::VULKAN } else { wgpu::Backends::DX12 };
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backend;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default()
    }))?;
    let info = adapter.get_info();
    eprintln!("adapter: {} ({:?}); {} triangles", info.name, info.backend, vertices.len()/3);
    if !adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
        return Err("selected wgpu backend/driver does not expose hardware ray queries; no software fallback".into());
    }
    let limits = adapter.limits();
    let size = (vertices.len()*std::mem::size_of::<capture::Vertex>()) as u64;
    if size > limits.max_buffer_size || size > u64::from(limits.max_storage_buffer_binding_size)
        || vertices.len()/3 > limits.max_blas_primitive_count as usize {
        return Err("scene exceeds adapter acceleration-structure or storage limits".into());
    }
    // Opt-in required by wgpu for its experimental native ray-query API.
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("Caustica Horizon capture"),
        required_features: wgpu::Features::EXPERIMENTAL_RAY_QUERY,
        required_limits: limits,
        experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
        ..Default::default()
    }))?;
    let vertices_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("terrain triangles"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::BLAS_INPUT,
    });
    let geom = wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3, vertex_count: vertices.len() as u32,
        index_format: None, index_count: None,
        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
    };
    let blas = device.create_blas(&wgpu::CreateBlasDescriptor {
        label: Some("captured terrain"), flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    }, wgpu::BlasGeometrySizeDescriptors::Triangles { descriptors: vec![geom.clone()] });
    let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("captured world"), flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build, max_instances: 1,
    });
    *tlas.index_mut(0) = Some(wgpu::TlasInstance::new(&blas,
        [1.,0.,0.,0., 0.,1.,0.,0., 0.,0.,1.,0.], 0, 255));
    let build = wgpu::BlasBuildEntry { blas: &blas,
        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
            size: &geom, vertex_buffer: &vertices_buf, first_vertex: 0, vertex_stride: 16,
            index_buffer: None, first_index: None, transform_buffer: None, transform_buffer_offset: None,
        }]) };
    let width = 640u32;
    let height = 360u32;
    let rotation = glam::Quat::from_euler(glam::EulerRot::YXZ,
        std::f32::consts::PI-camera.yaw.to_radians(), -camera.pitch.to_radians(), 0.);
    let params = Params { inv_view: glam::Mat4::from_quat(rotation).to_cols_array(),
        width, height, spp: 8, bounces: 3, tan_half_fov: (camera.fov_degrees.to_radians()/2.).tan(),
        aspect: width as f32/height as f32, pad: [0.;2] };
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"), contents: bytemuck::bytes_of(&params), usage: wgpu::BufferUsages::UNIFORM,
    });
    let byte_count = u64::from(width)*u64::from(height)*4;
    let output = device.create_buffer(&wgpu::BufferDescriptor { label: Some("pixels"), size: byte_count,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let readback = device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: byte_count,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("Caustica diffuse PT"),
        source: wgpu::ShaderSource::Wgsl(include_str!("trace.wgsl").into()) });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("trace"), layout: None, module: &shader, entry_point: Some("main"),
        compilation_options: Default::default(), cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None,
        layout: &pipeline.get_bind_group_layout(0), entries: &[
        wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: vertices_buf.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 3, resource: output.as_entire_binding() },
    ] });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.build_acceleration_structures(std::iter::once(&build), std::iter::once(&tlas));
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(width.div_ceil(8),height.div_ceil(8),1);
    }
    encoder.copy_buffer_to_buffer(&output,0,&readback,0,byte_count);
    queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read,move |result| { let _ = tx.send(result); });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let bytes = slice.get_mapped_range();
    let mut file = BufWriter::new(File::create(&args[2])?);
    write!(file,"P6\n{} {}\n255\n",width,height)?;
    for pixel in bytes.chunks_exact(4) { file.write_all(&pixel[..3])?; }
    file.flush()?;
    drop(bytes);
    readback.unmap();
    eprintln!("Wrote {}", args[2]);
    Ok(())
}
