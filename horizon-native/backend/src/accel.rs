// SPDX-License-Identifier: LGPL-3.0-or-later
//! The original four-slot terrain BLAS layout and TLAS instance encoding.

use ash::{Device, Instance, khr::acceleration_structure, vk};
use caustica_horizon_core::abi::{BUCKET_SOLID, TERRAIN_BUCKETS};

use crate::pipeline::Error;

pub struct AddressBuffer {
    device: Device,
    pub handle: vk::Buffer,
    pub address: vk::DeviceAddress,
    size: u64,
    memory: vk::DeviceMemory,
    properties: vk::MemoryPropertyFlags,
}

impl AddressBuffer {
    /// # Safety
    /// Both handles must be from the same physical device with BDA enabled.
    /// Callers must keep the buffer live until its last GPU access has retired.
    pub unsafe fn new(
        device: &Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        size: u64,
        usage: vk::BufferUsageFlags,
        required: vk::MemoryPropertyFlags,
    ) -> Result<Self, Error> {
        if size == 0 {
            return Err(Error::Unsupported("Vulkan buffer size must be nonzero"));
        }
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS);
        let handle = unsafe { device.create_buffer(&info, None) }?;
        let mut buffer = Self {
            device: device.clone(),
            handle,
            address: 0,
            size,
            memory: vk::DeviceMemory::null(),
            properties: vk::MemoryPropertyFlags::empty(),
        };
        let requirements = unsafe { device.get_buffer_memory_requirements(handle) };
        let (index, memory_type) = memory.memory_types[..memory.memory_type_count as usize]
            .iter()
            .enumerate()
            .filter(|(i, ty)| {
                requirements.memory_type_bits & (1 << i) != 0
                    && ty.property_flags.contains(required)
            })
            .max_by_key(|(_, ty)| {
                ty.property_flags
                    .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
            })
            .ok_or(Error::Unsupported(
                "no compatible memory type for Caustica's Vulkan buffer",
            ))?;
        buffer.properties = memory_type.property_flags;
        let mut bda =
            vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(index as u32)
            .push_next(&mut bda);
        buffer.memory = unsafe { device.allocate_memory(&info, None) }?;
        unsafe { device.bind_buffer_memory(handle, buffer.memory, 0) }?;
        buffer.address = unsafe {
            device.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(handle))
        };
        if buffer.address == 0 {
            return Err(Error::Unsupported(
                "Vulkan buffer has a null device address",
            ));
        }
        Ok(buffer)
    }

    /// # Safety
    /// This memory range must be idle and unavailable to concurrent users.
    pub unsafe fn upload(&mut self, offset: usize, data: &[u8]) -> Result<(), Error> {
        if !self
            .properties
            .contains(vk::MemoryPropertyFlags::HOST_VISIBLE)
            || offset
                .checked_add(data.len())
                .is_none_or(|end| end as u64 > self.size)
        {
            return Err(Error::Unsupported(
                "Vulkan buffer upload exceeds its mappable range",
            ));
        }
        let base = unsafe {
            self.device
                .map_memory(self.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
        }?;
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), base.cast::<u8>().add(offset), data.len())
        };
        let flush = if self
            .properties
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            Ok(())
        } else {
            unsafe {
                self.device
                    .flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                        .memory(self.memory)
                        .size(vk::WHOLE_SIZE)])
            }
        };
        unsafe { self.device.unmap_memory(self.memory) };
        flush?;
        Ok(())
    }

    /// # Safety
    /// GPU writes must be visible to the host and complete, and the memory
    /// cannot be accessed concurrently while it is mapped.
    pub unsafe fn read(&mut self, data: &mut [u8]) -> Result<(), Error> {
        if !self
            .properties
            .contains(vk::MemoryPropertyFlags::HOST_VISIBLE)
            || data.len() as u64 > self.size
        {
            return Err(Error::Unsupported(
                "Vulkan buffer read exceeds its mappable range",
            ));
        }
        let base = unsafe {
            self.device
                .map_memory(self.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
        }?;
        let visible = if self
            .properties
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            Ok(())
        } else {
            unsafe {
                self.device
                    .invalidate_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                        .memory(self.memory)
                        .size(vk::WHOLE_SIZE)])
            }
        };
        if visible.is_ok() {
            unsafe {
                std::ptr::copy_nonoverlapping(base.cast::<u8>(), data.as_mut_ptr(), data.len())
            };
        }
        unsafe { self.device.unmap_memory(self.memory) };
        visible?;
        Ok(())
    }
}

impl Drop for AddressBuffer {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_buffer(self.handle, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

pub struct Acceleration {
    loader: acceleration_structure::Device,
    pub handle: vk::AccelerationStructureKHR,
    pub address: vk::DeviceAddress,
    _storage: AddressBuffer,
}

impl Drop for Acceleration {
    fn drop(&mut self) {
        unsafe {
            self.loader
                .destroy_acceleration_structure(self.handle, None)
        };
    }
}

pub struct PendingBuild<'a> {
    loader: acceleration_structure::Device,
    device: &'a Device,
    memory: vk::PhysicalDeviceMemoryProperties,
    scratch_alignment: u64,
}

impl<'a> PendingBuild<'a> {
    /// # Safety
    /// `physical` and `device` must be live handles from `instance`. The logical
    /// device must enable acceleration structures, position fetch, and BDA.
    pub unsafe fn new(
        instance: &Instance,
        physical: vk::PhysicalDevice,
        device: &'a Device,
    ) -> Result<Self, Error> {
        let mut accel = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut accel);
        unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
        let scratch_alignment =
            u64::from(accel.min_acceleration_structure_scratch_offset_alignment);
        if !scratch_alignment.is_power_of_two() {
            return Err(Error::Unsupported(
                "invalid acceleration structure scratch alignment",
            ));
        }
        Ok(Self {
            loader: acceleration_structure::Device::new(instance, device),
            device,
            memory: unsafe { instance.get_physical_device_memory_properties(physical) },
            scratch_alignment,
        })
    }

    /// Record a BLAS build over the four contiguous triangle runs indexed by
    /// Caustica's original shader. An empty run retains its geometry index.
    ///
    /// # Safety
    /// `command` must be recording outside a render pass. Input addresses must
    /// name the supplied number of tightly packed float3 vertices and u32
    /// indices in build-input Vulkan buffers on this device. The caller must
    /// synchronize input, output and scratch access and retain them through
    /// completion of the command buffer's GPU work.
    pub unsafe fn terrain(
        &self,
        command: vk::CommandBuffer,
        vertices: vk::DeviceAddress,
        indices: vk::DeviceAddress,
        vertex_count: u32,
        triangles: [u32; TERRAIN_BUCKETS],
        lod: bool,
    ) -> Result<(Acceleration, AddressBuffer), Error> {
        if vertices == 0 || indices == 0 || vertex_count == 0 || triangles == [0; TERRAIN_BUCKETS] {
            return Err(Error::Unsupported("a terrain BLAS requires triangle data"));
        }
        let geometry_data = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
            .vertex_format(vk::Format::R32G32B32_SFLOAT)
            .vertex_data(vk::DeviceOrHostAddressConstKHR {
                device_address: vertices,
            })
            .vertex_stride(12)
            .max_vertex(vertex_count - 1)
            .index_type(vk::IndexType::UINT32)
            .index_data(vk::DeviceOrHostAddressConstKHR {
                device_address: indices,
            });
        let geometries = std::array::from_fn::<_, TERRAIN_BUCKETS, _>(|i| {
            let flags = if i == BUCKET_SOLID && !lod {
                vk::GeometryFlagsKHR::OPAQUE
            } else {
                vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION
            };
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
                .geometry(vk::AccelerationStructureGeometryDataKHR {
                    triangles: geometry_data,
                })
                .flags(flags)
        });
        let flags = vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE
            | vk::BuildAccelerationStructureFlagsKHR::ALLOW_DATA_ACCESS;
        let ranges = terrain_ranges(triangles).ok_or(Error::Unsupported(
            "terrain index byte offset exceeds Vulkan's 32-bit build range",
        ))?;
        unsafe {
            self.record(
                command,
                vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
                flags,
                &geometries,
                &triangles,
                &ranges,
            )
        }
    }

    /// # Safety
    /// `instances` must be an aligned build-input buffer with `count` complete
    /// instance records. Every referenced BLAS must remain live for the TLAS's
    /// GPU lifetime. The caller synchronizes access through command completion.
    pub unsafe fn top_level(
        &self,
        command: vk::CommandBuffer,
        instances: vk::DeviceAddress,
        count: u32,
    ) -> Result<(Acceleration, AddressBuffer), Error> {
        if instances == 0 || instances % 16 != 0 {
            return Err(Error::Unsupported(
                "TLAS instance buffer must have a nonzero 16-byte-aligned device address",
            ));
        }
        let instance_data = vk::AccelerationStructureGeometryInstancesDataKHR::default().data(
            vk::DeviceOrHostAddressConstKHR {
                device_address: instances,
            },
        );
        let geo = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::INSTANCES)
            .geometry(vk::AccelerationStructureGeometryDataKHR {
                instances: instance_data,
            });
        let range = vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(count);
        unsafe {
            self.record(
                command,
                vk::AccelerationStructureTypeKHR::TOP_LEVEL,
                vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE,
                &[geo],
                &[count],
                &[range],
            )
        }
    }

    /// Record Caustica's two-geometry entity BLAS. Horizon's atlas contains both
    /// solid texels and cutouts, so the second (any-hit) slot supplies its alpha test.
    ///
    /// # Safety
    /// Same input and lifetime requirements as [`Self::terrain`].
    pub unsafe fn entities(
        &self,
        command: vk::CommandBuffer,
        vertices: vk::DeviceAddress,
        indices: vk::DeviceAddress,
        vertex_count: u32,
        triangles: u32,
    ) -> Result<(Acceleration, AddressBuffer), Error> {
        if vertices == 0 || indices == 0 || vertex_count == 0 || triangles == 0 {
            return Err(Error::Unsupported("an entity BLAS requires triangle data"));
        }
        let data = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
            .vertex_format(vk::Format::R32G32B32_SFLOAT)
            .vertex_data(vk::DeviceOrHostAddressConstKHR {
                device_address: vertices,
            })
            .vertex_stride(12)
            .max_vertex(vertex_count - 1)
            .index_type(vk::IndexType::UINT32)
            .index_data(vk::DeviceOrHostAddressConstKHR {
                device_address: indices,
            });
        let geometry = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
            .geometry(vk::AccelerationStructureGeometryDataKHR { triangles: data });
        let geometries = [
            geometry.flags(vk::GeometryFlagsKHR::OPAQUE),
            geometry.flags(vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION),
        ];
        let ranges = [
            vk::AccelerationStructureBuildRangeInfoKHR::default(),
            vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(triangles),
        ];
        unsafe {
            self.record(
                command,
                vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
                vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_BUILD
                    | vk::BuildAccelerationStructureFlagsKHR::ALLOW_DATA_ACCESS,
                &geometries,
                &[0, triangles],
                &ranges,
            )
        }
    }

    unsafe fn record(
        &self,
        command: vk::CommandBuffer,
        ty: vk::AccelerationStructureTypeKHR,
        flags: vk::BuildAccelerationStructureFlagsKHR,
        geometries: &[vk::AccelerationStructureGeometryKHR<'_>],
        counts: &[u32],
        ranges: &[vk::AccelerationStructureBuildRangeInfoKHR],
    ) -> Result<(Acceleration, AddressBuffer), Error> {
        let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(ty)
            .flags(flags)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(geometries);
        let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
        unsafe {
            self.loader.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &info,
                counts,
                &mut sizes,
            )
        };
        let scratch_size = sizes
            .build_scratch_size
            .max(1)
            .checked_add(self.scratch_alignment - 1)
            .ok_or(Error::Unsupported("acceleration scratch size overflow"))?;
        let device_local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let scratch = unsafe {
            AddressBuffer::new(
                self.device,
                &self.memory,
                scratch_size,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                device_local,
            )
        }?;
        let storage = unsafe {
            AddressBuffer::new(
                self.device,
                &self.memory,
                sizes.acceleration_structure_size,
                vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR,
                device_local,
            )
        }?;
        let spec = vk::AccelerationStructureCreateInfoKHR::default()
            .ty(ty)
            .buffer(storage.handle)
            .size(sizes.acceleration_structure_size);
        let handle = unsafe { self.loader.create_acceleration_structure(&spec, None) }?;
        let mut built = Acceleration {
            loader: self.loader.clone(),
            handle,
            address: 0,
            _storage: storage,
        };
        built.address = unsafe {
            self.loader.get_acceleration_structure_device_address(
                &vk::AccelerationStructureDeviceAddressInfoKHR::default()
                    .acceleration_structure(handle),
            )
        };
        if built.address == 0 {
            return Err(Error::Unsupported(
                "Vulkan acceleration structure has a null address",
            ));
        }
        let aligned =
            (scratch.address + self.scratch_alignment - 1) & !(self.scratch_alignment - 1);
        let info =
            info.dst_acceleration_structure(handle)
                .scratch_data(vk::DeviceOrHostAddressKHR {
                    device_address: aligned,
                });
        unsafe {
            self.loader
                .cmd_build_acceleration_structures(command, &[info], &[ranges])
        };
        Ok((built, scratch))
    }
}

fn terrain_ranges(
    counts: [u32; TERRAIN_BUCKETS],
) -> Option<[vk::AccelerationStructureBuildRangeInfoKHR; TERRAIN_BUCKETS]> {
    let mut ranges = [vk::AccelerationStructureBuildRangeInfoKHR::default(); TERRAIN_BUCKETS];
    let mut offset = 0u32;
    for (range, count) in ranges.iter_mut().zip(counts) {
        *range = range.primitive_count(count).primitive_offset(offset);
        offset = offset.checked_add(count.checked_mul(3 * size_of::<u32>() as u32)?)?;
    }
    Some(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_ranges_keep_empty_geometry_slots() {
        let ranges = terrain_ranges([2, 0, 3, 0]).unwrap();
        assert_eq!(ranges.map(|range| range.primitive_offset), [0, 24, 24, 60]);
        assert_eq!(ranges.map(|range| range.primitive_count), [2, 0, 3, 0]);
        assert!(terrain_ranges([0, u32::MAX, 0, 0]).is_none());
    }
}
