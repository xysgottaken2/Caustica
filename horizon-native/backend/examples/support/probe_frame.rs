// SPDX-License-Identifier: LGPL-3.0-or-later

use std::error::Error;

use ash::{Device, vk};
use caustica_horizon_core::abi::{
    MaterialHeader, Section, TerrainPrim, WorldPush, WorldPushConstants,
};
use caustica_horizon_vulkan::{
    accel::AddressBuffer,
    pipeline::{FrameImages, RayPipeline, Raygen},
};

const WIDTH: u32 = 8;
const HEIGHT: u32 = 8;
const BYTES: usize = (WIDTH * HEIGHT * 8) as usize;
const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

struct Image<'a> {
    device: &'a Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

impl<'a> Image<'a> {
    fn new(
        device: &'a Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<Self, Box<dyn Error>> {
        let spec = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: WIDTH,
                height: HEIGHT,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage);
        let image = unsafe { device.create_image(&spec, None) }?;
        let mut result = Self {
            device,
            image,
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
        };
        let requirements = unsafe { device.get_image_memory_requirements(image) };
        let index = (0..memory.memory_type_count)
            .find(|&i| {
                requirements.memory_type_bits & (1 << i) != 0
                    && memory.memory_types[i as usize]
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .ok_or("no device-local memory for the probe image")?;
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(index);
        result.memory = unsafe { device.allocate_memory(&alloc, None) }?;
        unsafe { device.bind_image_memory(image, result.memory, 0) }?;
        let view = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(COLOR);
        result.view = unsafe { device.create_image_view(&view, None) }?;
        Ok(result)
    }

    fn transition(
        &self,
        old: vk::ImageLayout,
        new: vk::ImageLayout,
        src: vk::AccessFlags,
        dst: vk::AccessFlags,
    ) -> vk::ImageMemoryBarrier<'static> {
        vk::ImageMemoryBarrier::default()
            .image(self.image)
            .subresource_range(COLOR)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(src)
            .dst_access_mask(dst)
    }
}

impl Drop for Image<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_image_view(self.view, None);
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

struct Sampler<'a>(&'a Device, vk::Sampler);

impl Drop for Sampler<'_> {
    fn drop(&mut self) {
        unsafe { self.0.destroy_sampler(self.1, None) };
    }
}

pub(super) fn trace_and_readback(
    device: &Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    command: vk::CommandBuffer,
    queue_family: u32,
    tlas: vk::AccelerationStructureKHR,
    pipeline: &mut RayPipeline<'_>,
) -> Result<(), Box<dyn Error>> {
    let rgba = vk::Format::R16G16B16A16_SFLOAT;
    let rg = vk::Format::R16G16_SFLOAT;
    let r = vk::Format::R32_SFLOAT;
    let formats = [rgba, rgba, rgba, r, rg, rgba, rg, r, rgba, rgba];
    let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
    let outputs = formats
        .map(|format| Image::new(device, memory, format, usage))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let atlas = Image::new(
        device,
        memory,
        vk::Format::R8G8B8A8_UNORM,
        vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
    )?;
    let sampler = Sampler(device, unsafe {
        device.create_sampler(&vk::SamplerCreateInfo::default(), None)
    }?);
    let atlas_binding = vk::DescriptorImageInfo::default()
        .image_view(atlas.view)
        .sampler(sampler.1)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    let images = FrameImages {
        storage: std::array::from_fn(|i| outputs[i].view),
        block_atlas: atlas_binding,
        celestials: atlas_binding,
    };

    let allocate = |size, usage| unsafe {
        AddressBuffer::new(
            device,
            memory,
            size,
            usage,
            vk::MemoryPropertyFlags::HOST_VISIBLE,
        )
    };
    let upload = |data: &[u8]| {
        let mut buffer = allocate(data.len() as u64, vk::BufferUsageFlags::STORAGE_BUFFER)?;
        unsafe { buffer.upload(0, data) }?;
        Ok::<_, caustica_horizon_vulkan::pipeline::Error>(buffer)
    };
    let mut world = WorldPush::default();
    let identity = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
    world.inv_view_proj = identity;
    world.cur_view_proj = identity;
    world.prev_view_proj = identity;
    world.max_bounces = 3;
    world.spp = 2;
    world.sun_dir = [0.0, 0.6, 0.8, 1.0];
    world.light_dir = [0.0, 0.6, 0.8, 0.00465];
    world.light_radiance = [4.0, 4.0, 4.0, 0.0];
    world.weather = [0.0, 0.0, 1.0, 1.0];
    let prim = TerrainPrim {
        normal: [0.0, 0.0, 1.0, 0.0],
        tint: [1.0, 1.0, 1.0, 0.0],
        ..Default::default()
    };
    let material = MaterialHeader {
        albedo_uv: [0.0, 0.0, 1.0, 1.0],
        params: [1.0, 0.0, 1.5, 0.0],
        ..Default::default()
    };
    let uv = [[0.0f32, 0.0], [1.0, 0.0], [0.5, 1.0]];
    // These ABI types use explicit padding and checked shader offsets.
    let (world, prim, material, uv) = unsafe {
        (
            upload(record_bytes(&world))?,
            upload(record_bytes(&prim))?,
            upload(record_bytes(&material))?,
            upload(record_bytes(&uv))?,
        )
    };
    let section = Section {
        prim_addr: prim.address,
        uv_addr: uv.address,
        tri_base: [0, 1, 1, 1],
    };
    let table = upload(unsafe { record_bytes(&section) })?;
    let paths = allocate(
        u64::from(WIDTH * HEIGHT) * 2 * 48,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )?;
    let mut readback = allocate((2 * BYTES) as u64, vk::BufferUsageFlags::TRANSFER_DST)?;
    let push = WorldPushConstants {
        world_push_addr: world.address,
        table_addr: table.address,
        material_table_addr: material.address,
        path_queue_addr: paths.address,
        ..Default::default()
    };

    let ray = vk::PipelineStageFlags::RAY_TRACING_SHADER_KHR;
    let transfer = vk::PipelineStageFlags::TRANSFER;
    let undefined = vk::ImageLayout::UNDEFINED;
    let general = vk::ImageLayout::GENERAL;
    let transfer_src = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    let transfer_dst = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    let shader_write = vk::AccessFlags::SHADER_WRITE;
    let shader_read = vk::AccessFlags::SHADER_READ;
    let no_access = vk::AccessFlags::empty();
    let image_init: Vec<_> = outputs
        .iter()
        .map(|image| image.transition(undefined, general, no_access, shader_write))
        .collect();
    let blit = vk::BufferImageCopy::default()
        .image_extent(vk::Extent3D {
            width: WIDTH,
            height: HEIGHT,
            depth: 1,
        })
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        );
    let memory_barrier = |src, dst| {
        vk::MemoryBarrier::default()
            .src_access_mask(src)
            .dst_access_mask(dst)
    };
    let flags = vk::DependencyFlags::empty();
    unsafe {
        pipeline.write_frame(0, tlas, &images);
        device.cmd_pipeline_barrier(
            command,
            vk::PipelineStageFlags::TOP_OF_PIPE,
            transfer,
            flags,
            &[],
            &[],
            &[atlas.transition(
                undefined,
                transfer_dst,
                no_access,
                vk::AccessFlags::TRANSFER_WRITE,
            )],
        );
        device.cmd_clear_color_image(
            command,
            atlas.image,
            transfer_dst,
            &vk::ClearColorValue {
                float32: [0.7, 0.6, 0.4, 1.0],
            },
            &[COLOR],
        );
        device.cmd_pipeline_barrier(
            command,
            transfer,
            ray,
            flags,
            &[],
            &[],
            &[atlas.transition(
                transfer_dst,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::TRANSFER_WRITE,
                shader_read,
            )],
        );
        device.cmd_pipeline_barrier(
            command,
            vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR,
            ray,
            flags,
            &[memory_barrier(
                vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR,
                vk::AccessFlags::ACCELERATION_STRUCTURE_READ_KHR,
            )],
            &[],
            &image_init,
        );
        pipeline.trace(command, 0, Raygen::Primary, [WIDTH, HEIGHT], &push);
        device.cmd_pipeline_barrier(
            command,
            ray,
            ray,
            flags,
            &[memory_barrier(shader_write, shader_read | shader_write)],
            &[],
            &[],
        );
        pipeline.trace(command, 0, Raygen::Indirect, [WIDTH, HEIGHT], &push);
        let transfers = [0, 1].map(|i| {
            outputs[i].transition(
                general,
                transfer_src,
                shader_write,
                vk::AccessFlags::TRANSFER_READ,
            )
        });
        device.cmd_pipeline_barrier(command, ray, transfer, flags, &[], &[], &transfers);
        for (index, image) in outputs[..2].iter().enumerate() {
            device.cmd_copy_image_to_buffer(
                command,
                image.image,
                transfer_src,
                readback.handle,
                &[blit.buffer_offset((index * BYTES) as u64)],
            );
        }
        device.cmd_pipeline_barrier(
            command,
            transfer,
            vk::PipelineStageFlags::HOST,
            flags,
            &[memory_barrier(
                vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::HOST_READ,
            )],
            &[],
            &[],
        );
        device.end_command_buffer(command)?;
        let queue = device.get_device_queue(queue_family, 0);
        device.queue_submit(
            queue,
            &[vk::SubmitInfo::default().command_buffers(&[command])],
            vk::Fence::null(),
        )?;
        device.queue_wait_idle(queue)?;
    }

    let mut pixels = [0u8; 2 * BYTES];
    unsafe { readback.read(&mut pixels) }?;
    let (radiance, normals) = pixels.split_at(BYTES);
    let mut lit = 0;
    for pixel in radiance.chunks_exact(8) {
        let rgb = std::array::from_fn::<_, 3, _>(|i| {
            u16::from_ne_bytes([pixel[2 * i], pixel[2 * i + 1]])
        });
        if rgb.iter().any(|component| component & 0x7c00 == 0x7c00) {
            return Err("trace produced non-finite radiance".into());
        }
        lit += usize::from(
            rgb.iter()
                .any(|component| *component > 0 && component & 0x8000 == 0),
        );
    }
    if lit == 0 {
        return Err("trace produced no radiance".into());
    }
    let hits = normals
        .chunks_exact(8)
        .filter(|pixel| {
            u16::from_ne_bytes([pixel[4], pixel[5]]) == 0x3c00 // front normal +1 in binary16
        })
        .count();
    if hits == 0 || hits == (WIDTH * HEIGHT) as usize {
        return Err("the guide buffer must contain both geometry hits and sky misses".into());
    }
    println!(
        "Read back finite HDR radiance from the original primary and indirect passes ({lit}/{} lit pixels, {hits} triangle hits).",
        WIDTH * HEIGHT
    );
    Ok(())
}

/// `T` must consist entirely of initialized bytes with the original shader ABI.
unsafe fn record_bytes<T>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(std::ptr::from_ref(value).cast(), size_of::<T>()) }
}
