// SPDX-License-Identifier: LGPL-3.0-or-later

use std::{fmt, io, path::Path};

use ash::{Device, Instance, khr::ray_tracing_pipeline, util::read_spv, vk};
use caustica_horizon_core::abi::{
    SBT_ENTITY_OFFSET, SBT_HIT_GROUP_COUNT, TERRAIN_BUCKETS, WorldPushConstants, sbt_layout,
};

pub const FRAME_SLOTS: u32 = 6;
pub const STORAGE_BINDINGS: [u32; 10] = [1, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const RAYGENS: u32 = 2;
const MISSES: u32 = 2;
const GENERAL_GROUPS: u32 = RAYGENS + MISSES;
const GROUP_COUNT: u32 = GENERAL_GROUPS + SBT_HIT_GROUP_COUNT;
const HIT: vk::ShaderStageFlags = vk::ShaderStageFlags::CLOSEST_HIT_KHR;
const ANY_HIT: vk::ShaderStageFlags = vk::ShaderStageFlags::ANY_HIT_KHR;
const MISS: vk::ShaderStageFlags = vk::ShaderStageFlags::MISS_KHR;
const RAYGEN: vk::ShaderStageFlags = vk::ShaderStageFlags::RAYGEN_KHR;
const PUSH_BYTES: usize = size_of::<WorldPushConstants>();

#[derive(Debug)]
pub enum Error {
    Vulkan(vk::Result),
    Shader {
        name: &'static str,
        source: io::Error,
    },
    Unsupported(&'static str),
}

impl From<vk::Result> for Error {
    fn from(value: vk::Result) -> Self {
        Self::Vulkan(value)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vulkan(result) => write!(f, "Vulkan error {result:?}"),
            Self::Shader { name, source } => write!(f, "shader {name}: {source}"),
            Self::Unsupported(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug)]
pub enum Raygen {
    Primary,
    Indirect,
}

pub struct FrameImages {
    /// Radiance output followed by the nine guide outputs in shader binding order.
    pub storage: [vk::ImageView; STORAGE_BINDINGS.len()],
    pub block_atlas: vk::DescriptorImageInfo,
    pub celestials: vk::DescriptorImageInfo,
}

pub struct RayPipeline<'a> {
    device: &'a Device,
    rt: ray_tracing_pipeline::Device,
    frame_layout: vk::DescriptorSetLayout,
    bindless_layout: vk::DescriptorSetLayout,
    frame_pool: vk::DescriptorPool,
    bindless_pool: vk::DescriptorPool,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    frames: Vec<vk::DescriptorSet>,
    bindless: vk::DescriptorSet,
    bindless_capacity: u32,
    sbt: vk::Buffer,
    sbt_memory: vk::DeviceMemory,
    sbt_address: vk::DeviceAddress,
    stride: vk::DeviceSize,
}

impl<'a> RayPipeline<'a> {
    /// # Safety
    /// All handles must belong to the same live Vulkan instance. The device must
    /// have Caustica's RT and descriptor-indexing features enabled. Set the SER
    /// and OMM flags only if their Vulkan features are enabled on this device.
    pub unsafe fn new(
        instance: &Instance,
        physical: vk::PhysicalDevice,
        device: &'a Device,
        shaders: &Path,
        bindless_capacity: u32,
        ser: bool,
        omm: bool,
    ) -> Result<Self, Error> {
        let mut rt_properties = vk::PhysicalDeviceRayTracingPipelinePropertiesKHR::default();
        let mut indexing = vk::PhysicalDeviceDescriptorIndexingProperties::default();
        let limits = {
            let mut properties = vk::PhysicalDeviceProperties2::default()
                .push_next(&mut rt_properties)
                .push_next(&mut indexing);
            unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
            properties.properties.limits
        };
        let total_samplers = bindless_capacity
            .checked_mul(4)
            .ok_or(Error::Unsupported("bindless capacity overflow"))?;
        let sampled_limit = [
            indexing.max_per_stage_descriptor_update_after_bind_samplers,
            indexing.max_descriptor_set_update_after_bind_samplers,
            indexing.max_per_stage_descriptor_update_after_bind_sampled_images,
            indexing.max_descriptor_set_update_after_bind_sampled_images,
        ]
        .into_iter()
        .min()
        .unwrap_or(0);
        // The closest-hit stage also accesses the block atlas in set 0.
        if bindless_capacity == 0
            || total_samplers >= sampled_limit
            || total_samplers >= indexing.max_per_stage_update_after_bind_resources
            || total_samplers > indexing.max_update_after_bind_descriptors_in_all_pools
            || limits.max_push_constants_size < PUSH_BYTES as u32
        {
            return Err(Error::Unsupported(
                "device limits are insufficient for Caustica's descriptor layout",
            ));
        }

        let mut result = Self {
            device,
            rt: ray_tracing_pipeline::Device::new(instance, device),
            frame_layout: vk::DescriptorSetLayout::null(),
            bindless_layout: vk::DescriptorSetLayout::null(),
            frame_pool: vk::DescriptorPool::null(),
            bindless_pool: vk::DescriptorPool::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            frames: Vec::new(),
            bindless: vk::DescriptorSet::null(),
            bindless_capacity,
            sbt: vk::Buffer::null(),
            sbt_memory: vk::DeviceMemory::null(),
            sbt_address: 0,
            stride: 0,
        };
        unsafe {
            result.create_descriptors(total_samplers)?;
            result.create_pipeline(shaders, ser, omm)?;
            result.create_sbt(instance, physical, rt_properties)?;
        }
        Ok(result)
    }

    unsafe fn create_descriptors(&mut self, total_samplers: u32) -> Result<(), Error> {
        let image = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        let storage = vk::DescriptorType::STORAGE_IMAGE;
        let accel = vk::DescriptorType::ACCELERATION_STRUCTURE_KHR;
        let frame_bindings: Vec<_> = [
            binding(0, accel, 1, RAYGEN),
            binding(2, image, 1, HIT | ANY_HIT),
            binding(12, image, 1, MISS),
        ]
        .into_iter()
        .chain(STORAGE_BINDINGS.map(|index| binding(index, storage, 1, RAYGEN)))
        .collect();
        let frame_sizes = [
            pool_size(accel, FRAME_SLOTS),
            pool_size(storage, FRAME_SLOTS * STORAGE_BINDINGS.len() as u32),
            pool_size(image, FRAME_SLOTS * 2),
        ];
        let bindless_bindings = [
            binding(0, image, self.bindless_capacity, HIT | ANY_HIT),
            binding(1, image, self.bindless_capacity, HIT),
            binding(2, image, self.bindless_capacity, HIT),
            binding(3, image, self.bindless_capacity, HIT),
        ];
        let partial = vk::DescriptorBindingFlags::PARTIALLY_BOUND;
        let flags = [
            partial | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND,
            partial,
            partial,
            partial,
        ];
        let mut binding_flags =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let bindless_sizes = [pool_size(image, total_samplers)];

        unsafe {
            self.frame_layout = self.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&frame_bindings),
                None,
            )?;
            self.bindless_layout = self.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                    .bindings(&bindless_bindings)
                    .push_next(&mut binding_flags),
                None,
            )?;
            self.frame_pool = self.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(FRAME_SLOTS)
                    .pool_sizes(&frame_sizes),
                None,
            )?;
            self.bindless_pool = self.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                    .max_sets(1)
                    .pool_sizes(&bindless_sizes),
                None,
            )?;
            self.frames = self.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.frame_pool)
                    .set_layouts(&[self.frame_layout; FRAME_SLOTS as usize]),
            )?;
            self.bindless = self.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(self.bindless_pool)
                    .set_layouts(&[self.bindless_layout]),
            )?[0];
            let push = [vk::PushConstantRange::default()
                .stage_flags(HIT | ANY_HIT | MISS | RAYGEN)
                .size(PUSH_BYTES as u32)];
            self.layout = self.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[self.frame_layout, self.bindless_layout])
                    .push_constant_ranges(&push),
                None,
            )?;
        }
        Ok(())
    }

    unsafe fn create_pipeline(
        &mut self,
        shaders: &Path,
        ser: bool,
        omm: bool,
    ) -> Result<(), Error> {
        let indirect = if ser {
            "world_ser.rgen.spv"
        } else {
            "world.rgen.spv"
        };
        let files = [
            ("world_primary.rgen.spv", RAYGEN),
            (indirect, RAYGEN),
            ("world.rmiss.spv", MISS),
            ("world_guide.rmiss.spv", MISS),
            ("world.rchit.spv", HIT),
            ("world.rahit.spv", ANY_HIT),
        ];
        let mut modules = ShaderModules {
            device: self.device,
            modules: Vec::new(),
        };
        for (name, _) in files {
            let err = |source| Error::Shader { name, source };
            let path = std::fs::File::open(shaders.join(name)).map_err(err)?;
            let code = read_spv(&mut io::BufReader::new(path)).map_err(err)?;
            modules.modules.push(unsafe {
                self.device
                    .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)
            }?);
        }
        let stages: Vec<_> = modules
            .modules
            .iter()
            .zip(files)
            .map(|(&module, (_, stage))| {
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(stage)
                    .module(module)
                    .name(c"main")
            })
            .collect();
        let groups = std::array::from_fn::<_, { GROUP_COUNT as usize }, _>(|index| {
            let index = index as u32;
            let unused = vk::SHADER_UNUSED_KHR;
            let group = vk::RayTracingShaderGroupCreateInfoKHR::default()
                .general_shader(unused)
                .closest_hit_shader(unused)
                .any_hit_shader(unused)
                .intersection_shader(unused);
            if index < GENERAL_GROUPS {
                group
                    .ty(vk::RayTracingShaderGroupTypeKHR::GENERAL)
                    .general_shader(index)
            } else {
                group
                    .ty(vk::RayTracingShaderGroupTypeKHR::TRIANGLES_HIT_GROUP)
                    .closest_hit_shader(GENERAL_GROUPS)
                    .any_hit_shader(if uses_any_hit(index - GENERAL_GROUPS) {
                        GENERAL_GROUPS + 1
                    } else {
                        unused
                    })
            }
        });
        let flags = if omm {
            vk::PipelineCreateFlags::RAY_TRACING_OPACITY_MICROMAP_EXT
        } else {
            vk::PipelineCreateFlags::empty()
        };
        let info = vk::RayTracingPipelineCreateInfoKHR::default()
            .flags(flags)
            .stages(&stages)
            .groups(&groups)
            .max_pipeline_ray_recursion_depth(1)
            .layout(self.layout);
        match unsafe {
            self.rt.create_ray_tracing_pipelines(
                vk::DeferredOperationKHR::null(),
                vk::PipelineCache::null(),
                &[info],
                None,
            )
        } {
            Ok(pipelines) => self.pipeline = pipelines[0],
            Err((pipelines, error)) => {
                for pipeline in pipelines.into_iter().filter(|p| *p != vk::Pipeline::null()) {
                    unsafe { self.device.destroy_pipeline(pipeline, None) };
                }
                return Err(error.into());
            }
        }
        Ok(())
    }

    unsafe fn create_sbt(
        &mut self,
        instance: &Instance,
        physical: vk::PhysicalDevice,
        properties: vk::PhysicalDeviceRayTracingPipelinePropertiesKHR<'_>,
    ) -> Result<(), Error> {
        let handle = properties.shader_group_handle_size as usize;
        let align = u64::from(properties.shader_group_base_alignment);
        let (stride, bytes) = sbt_layout(
            properties.shader_group_handle_size,
            properties.shader_group_handle_alignment,
            properties.shader_group_base_alignment,
            properties.max_shader_group_stride,
            RAYGENS,
            MISSES,
        )
        .ok_or(Error::Unsupported("invalid shader binding table limits"))?;
        let handles = unsafe {
            self.rt.get_ray_tracing_shader_group_handles(
                self.pipeline,
                0,
                GROUP_COUNT,
                handle * GROUP_COUNT as usize,
            )
        }?;
        let info = vk::BufferCreateInfo::default()
            .size(bytes + align - 1)
            .usage(
                vk::BufferUsageFlags::SHADER_BINDING_TABLE_KHR
                    | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
            );
        self.sbt = unsafe { self.device.create_buffer(&info, None) }?;
        let requirements = unsafe { self.device.get_buffer_memory_requirements(self.sbt) };
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let visible = vk::MemoryPropertyFlags::HOST_VISIBLE;
        let coherent = vk::MemoryPropertyFlags::HOST_COHERENT;
        let index = (0..memory.memory_type_count)
            .filter(|&i| {
                requirements.memory_type_bits & (1 << i) != 0
                    && memory.memory_types[i as usize]
                        .property_flags
                        .contains(visible)
            })
            .max_by_key(|&i| {
                memory.memory_types[i as usize]
                    .property_flags
                    .contains(coherent)
            })
            .ok_or(Error::Unsupported(
                "no host-visible memory for the shader binding table",
            ))?;
        let mut flags =
            vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
        let allocate = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(index)
            .push_next(&mut flags);
        self.sbt_memory = unsafe { self.device.allocate_memory(&allocate, None) }?;
        unsafe { self.device.bind_buffer_memory(self.sbt, self.sbt_memory, 0) }?;
        let address = unsafe {
            self.device
                .get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(self.sbt))
        };
        if address == 0 {
            return Err(Error::Unsupported(
                "shader binding table has a null address",
            ));
        }
        let offset = address.wrapping_neg() & (align - 1);
        let mapped = unsafe {
            self.device.map_memory(
                self.sbt_memory,
                0,
                vk::WHOLE_SIZE,
                vk::MemoryMapFlags::empty(),
            )
        }?;
        let records = unsafe {
            std::slice::from_raw_parts_mut(mapped.cast::<u8>().add(offset as usize), bytes as usize)
        };
        records.fill(0);
        for (record, raw) in records
            .chunks_exact_mut(stride as usize)
            .zip(handles.chunks_exact(handle))
        {
            record[..handle].copy_from_slice(raw);
        }
        let flushed = if memory.memory_types[index as usize]
            .property_flags
            .contains(coherent)
        {
            Ok(())
        } else {
            unsafe {
                self.device
                    .flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                        .memory(self.sbt_memory)
                        .size(vk::WHOLE_SIZE)])
            }
        };
        unsafe { self.device.unmap_memory(self.sbt_memory) };
        flushed?;
        self.sbt_address = address + offset;
        self.stride = u64::from(stride);
        Ok(())
    }

    /// # Safety
    /// The slot's previous command buffers must have completed. The TLAS and
    /// images must be from this device and live until the new GPU use completes.
    pub unsafe fn write_frame(
        &mut self,
        slot: usize,
        tlas: vk::AccelerationStructureKHR,
        images: &FrameImages,
    ) {
        let set = self.frames[slot];
        let tlas = [tlas];
        let mut accel = vk::WriteDescriptorSetAccelerationStructureKHR::default()
            .acceleration_structures(&tlas);
        let storage = images.storage.map(|view| {
            vk::DescriptorImageInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::GENERAL)
        });
        let mut writes = Vec::with_capacity(STORAGE_BINDINGS.len() + 3);
        writes.push(
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_count(1)
                .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                .push_next(&mut accel),
        );
        for (binding, info) in STORAGE_BINDINGS.into_iter().zip(&storage) {
            writes.push(write_image(
                set,
                binding,
                0,
                vk::DescriptorType::STORAGE_IMAGE,
                info,
            ));
        }
        for (binding, info) in [(2, &images.block_atlas), (12, &images.celestials)] {
            writes.push(write_image(
                set,
                binding,
                0,
                vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                info,
            ));
        }
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
    }

    /// # Safety
    /// The sampler and view must be usable for all GPU work that accesses this
    /// slot. All work using the old binding must have completed before reuse.
    pub unsafe fn write_texture(
        &mut self,
        binding: u32,
        slot: u32,
        info: &vk::DescriptorImageInfo,
    ) {
        assert!(binding < 4 && slot < self.bindless_capacity);
        let write = write_image(
            self.bindless,
            binding,
            slot,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            info,
        );
        unsafe { self.device.update_descriptor_sets(&[write], &[]) };
    }

    /// # Safety
    /// `command` must be recording on this device outside a render pass. The
    /// caller must establish the layout, memory and lifetime of all resources
    /// referenced by the descriptors and push constants, including the SBT.
    /// Keep this pipeline alive until the recorded GPU work completes.
    pub unsafe fn trace(
        &self,
        command: vk::CommandBuffer,
        slot: usize,
        pass: Raygen,
        extent: [u32; 2],
        push: &WorldPushConstants,
    ) {
        let sets = [self.frames[slot], self.bindless];
        // Every byte of this ABI struct belongs to a u64 or u32 member.
        let bytes = unsafe {
            std::slice::from_raw_parts(std::ptr::from_ref(push).cast::<u8>(), PUSH_BYTES)
        };
        let region = |group: u32, count: u32| {
            vk::StridedDeviceAddressRegionKHR::default()
                .device_address(self.sbt_address + self.stride * u64::from(group))
                .stride(self.stride)
                .size(self.stride * u64::from(count))
        };
        unsafe {
            self.device.cmd_bind_pipeline(
                command,
                vk::PipelineBindPoint::RAY_TRACING_KHR,
                self.pipeline,
            );
            self.device.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::RAY_TRACING_KHR,
                self.layout,
                0,
                &sets,
                &[],
            );
            self.device.cmd_push_constants(
                command,
                self.layout,
                RAYGEN | HIT | ANY_HIT | MISS,
                0,
                bytes,
            );
            self.rt.cmd_trace_rays(
                command,
                &region(pass as u32, 1),
                &region(RAYGENS, MISSES),
                &region(GENERAL_GROUPS, SBT_HIT_GROUP_COUNT),
                &vk::StridedDeviceAddressRegionKHR::default(),
                extent[0],
                extent[1],
                1,
            );
        }
    }
}

impl Drop for RayPipeline<'_> {
    fn drop(&mut self) {
        // The unsafe recording APIs require callers to retire GPU use before drop.
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_pool(self.frame_pool, None);
            self.device
                .destroy_descriptor_pool(self.bindless_pool, None);
            self.device
                .destroy_descriptor_set_layout(self.frame_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.bindless_layout, None);
            self.device.destroy_buffer(self.sbt, None);
            self.device.free_memory(self.sbt_memory, None);
        }
    }
}

struct ShaderModules<'a> {
    device: &'a Device,
    modules: Vec<vk::ShaderModule>,
}

impl Drop for ShaderModules<'_> {
    fn drop(&mut self) {
        for &module in &self.modules {
            unsafe { self.device.destroy_shader_module(module, None) };
        }
    }
}

fn uses_any_hit(group: u32) -> bool {
    match group {
        0..4 => matches!(group, 1 | 3),
        4..SBT_ENTITY_OFFSET => group != 4,
        _ => (group - SBT_ENTITY_OFFSET) % TERRAIN_BUCKETS as u32 == 1,
    }
}

fn binding(
    index: u32,
    ty: vk::DescriptorType,
    count: u32,
    stages: vk::ShaderStageFlags,
) -> vk::DescriptorSetLayoutBinding<'static> {
    vk::DescriptorSetLayoutBinding::default()
        .binding(index)
        .descriptor_type(ty)
        .descriptor_count(count)
        .stage_flags(stages)
}

fn pool_size(ty: vk::DescriptorType, count: u32) -> vk::DescriptorPoolSize {
    vk::DescriptorPoolSize::default()
        .ty(ty)
        .descriptor_count(count)
}

fn write_image(
    set: vk::DescriptorSet,
    binding: u32,
    slot: u32,
    ty: vk::DescriptorType,
    info: &vk::DescriptorImageInfo,
) -> vk::WriteDescriptorSet<'_> {
    vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(binding)
        .dst_array_element(slot)
        .descriptor_type(ty)
        .image_info(std::slice::from_ref(info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_hit_groups_match_terrain_shadow_and_entity_order() {
        let groups: Vec<_> = (0..SBT_HIT_GROUP_COUNT)
            .filter(|&group| uses_any_hit(group))
            .collect();
        assert_eq!(groups, [1, 3, 5, 6, 7, 9, 13]);
    }
}
