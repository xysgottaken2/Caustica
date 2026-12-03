// SPDX-License-Identifier: LGPL-3.0-or-later
//! Use a physical Vulkan device to run the original ray pipeline offscreen.

#[path = "support/probe_frame.rs"]
mod probe_frame;

use std::{error::Error, path::Path};

use ash::{Entry, Instance, khr, vk};
use caustica_horizon_vulkan::accel::{AddressBuffer, PendingBuild};
use caustica_horizon_vulkan::pipeline::RayPipeline;

fn main() -> Result<(), Box<dyn Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .ok_or("expected a compiled Caustica shader directory")?;
    let entry = unsafe { Entry::load()? };
    let app = vk::ApplicationInfo::default()
        .application_name(c"Caustica pipeline probe")
        .api_version(vk::API_VERSION_1_3);
    let instance = unsafe {
        entry.create_instance(
            &vk::InstanceCreateInfo::default().application_info(&app),
            None,
        )?
    };
    let result = probe(&instance, Path::new(&directory));
    unsafe { instance.destroy_instance(None) };
    result
}

fn probe(instance: &Instance, shaders: &Path) -> Result<(), Box<dyn Error>> {
    let extensions = [
        khr::acceleration_structure::NAME,
        khr::deferred_host_operations::NAME,
        khr::ray_tracing_pipeline::NAME,
        khr::ray_tracing_position_fetch::NAME,
        khr::ray_query::NAME,
    ];
    for physical in unsafe { instance.enumerate_physical_devices()? } {
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        let offered = unsafe { instance.enumerate_device_extension_properties(physical)? };
        let queues = unsafe { instance.get_physical_device_queue_family_properties(physical) };
        let queue_family = queues.iter().position(|q| {
            q.queue_count > 0
                && q.queue_flags
                    .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
        });
        if properties.api_version < vk::API_VERSION_1_3
            || !extensions.iter().all(|&name| {
                offered
                    .iter()
                    .any(|e| e.extension_name_as_c_str() == Ok(name))
            })
        {
            continue;
        }
        let Some(queue_family) = queue_family else {
            continue;
        };
        let mut address_and_descriptors = vk::PhysicalDeviceVulkan12Features::default();
        let mut acceleration = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
        let mut pipeline = vk::PhysicalDeviceRayTracingPipelineFeaturesKHR::default();
        let mut positions = vk::PhysicalDeviceRayTracingPositionFetchFeaturesKHR::default();
        let mut query = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
        let core = {
            let mut features = vk::PhysicalDeviceFeatures2::default()
                .push_next(&mut address_and_descriptors)
                .push_next(&mut acceleration)
                .push_next(&mut pipeline)
                .push_next(&mut positions)
                .push_next(&mut query);
            unsafe { instance.get_physical_device_features2(physical, &mut features) };
            features.features
        };
        if [
            core.shader_int64,
            core.shader_storage_image_extended_formats,
            address_and_descriptors.buffer_device_address,
            address_and_descriptors.runtime_descriptor_array,
            address_and_descriptors.descriptor_binding_partially_bound,
            address_and_descriptors.descriptor_binding_sampled_image_update_after_bind,
            address_and_descriptors.shader_sampled_image_array_non_uniform_indexing,
            acceleration.acceleration_structure,
            pipeline.ray_tracing_pipeline,
            positions.ray_tracing_position_fetch,
            query.ray_query,
        ]
        .contains(&vk::FALSE)
        {
            continue;
        }
        let mut address_and_descriptors = vk::PhysicalDeviceVulkan12Features::default()
            .buffer_device_address(true)
            .runtime_descriptor_array(true)
            .descriptor_binding_partially_bound(true)
            .descriptor_binding_sampled_image_update_after_bind(true)
            .shader_sampled_image_array_non_uniform_indexing(true);
        let mut acceleration = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default()
            .acceleration_structure(true);
        let mut pipeline =
            vk::PhysicalDeviceRayTracingPipelineFeaturesKHR::default().ray_tracing_pipeline(true);
        let mut positions = vk::PhysicalDeviceRayTracingPositionFetchFeaturesKHR::default()
            .ray_tracing_position_fetch(true);
        let mut query = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
        let core = vk::PhysicalDeviceFeatures::default()
            .shader_int64(true)
            .shader_storage_image_extended_formats(true);
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family as u32)
            .queue_priorities(&[1.0])];
        let names = extensions.map(std::ffi::CStr::as_ptr);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .enabled_features(&core)
            .push_next(&mut address_and_descriptors)
            .push_next(&mut acceleration)
            .push_next(&mut pipeline)
            .push_next(&mut positions)
            .push_next(&mut query);
        let device = unsafe { instance.create_device(physical, &info, None)? };
        let result = (|| -> Result<(), Box<dyn Error>> {
            let mut pipeline = unsafe {
                RayPipeline::new(
                    instance, physical, &device, shaders, 512, false, false, false,
                )
            }?;
            build_probe_scene(
                instance,
                physical,
                &device,
                queue_family as u32,
                &mut pipeline,
            )
        })();
        unsafe { device.destroy_device(None) };
        result?;
        let name = properties.device_name_as_c_str()?.to_string_lossy();
        println!(
            "Created Caustica's original Vulkan ray pipeline and built terrain BLAS and TLAS on {name}."
        );
        return Ok(());
    }
    Err("no adapter offers the feature set required by the original Caustica pipeline".into())
}

fn build_probe_scene(
    instance: &Instance,
    physical: vk::PhysicalDevice,
    device: &ash::Device,
    queue_family: u32,
    pipeline: &mut RayPipeline,
) -> Result<(), Box<dyn Error>> {
    let info = vk::CommandPoolCreateInfo::default().queue_family_index(queue_family);
    let pool = unsafe { device.create_command_pool(&info, None) }?;
    let result = (|| -> Result<(), Box<dyn Error>> {
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        let command = unsafe { device.allocate_command_buffers(&info) }?[0];
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let upload = |bytes: &[u8]| {
            let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
            let mut buffer = unsafe {
                AddressBuffer::new(
                    device,
                    &memory,
                    bytes.len() as u64,
                    usage,
                    vk::MemoryPropertyFlags::HOST_VISIBLE,
                )
            }?;
            unsafe { buffer.upload(0, bytes) }?;
            Ok::<_, caustica_horizon_vulkan::pipeline::Error>(buffer)
        };
        let vertices: Vec<u8> = [-1.0f32, -1.0, -2.0, 1.0, -1.0, -2.0, 0.0, 1.0, -2.0]
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .collect();
        let indices: Vec<u8> = [0u32, 1, 2]
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        let vertices = upload(&vertices)?;
        let indices = upload(&indices)?;
        let builds = unsafe { PendingBuild::new(instance, physical, device) }?;
        unsafe {
            device.begin_command_buffer(
                command,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
        }?;
        let (blas, _blas_scratch) = unsafe {
            builds.terrain(
                command,
                vertices.address,
                indices.address,
                3,
                [1, 0, 0, 0],
                false,
            )
        }?;
        let transform = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ];
        let instances: Vec<u8> = transform
            .into_iter()
            .flat_map(f32::to_ne_bytes)
            .chain((0xf7u32 << 24).to_ne_bytes())
            .chain(0u32.to_ne_bytes())
            .chain(blas.address.to_ne_bytes())
            .collect();
        let instances = upload(&instances)?;
        let stages = vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR;
        let dependency = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR)
            .dst_access_mask(vk::AccessFlags::ACCELERATION_STRUCTURE_READ_KHR);
        unsafe {
            device.cmd_pipeline_barrier(
                command,
                stages,
                stages,
                vk::DependencyFlags::empty(),
                &[dependency],
                &[],
                &[],
            )
        };
        let (tlas, _tlas_scratch) = unsafe { builds.top_level(command, instances.address, 1) }?;
        probe_frame::trace_and_readback(
            device,
            &memory,
            command,
            queue_family,
            tlas.handle,
            pipeline,
        )
    })();
    unsafe { device.destroy_command_pool(pool, None) };
    result
}
