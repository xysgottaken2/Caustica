// SPDX-License-Identifier: LGPL-3.0-or-later
//! Extra Vulkan device features required by the original Caustica pipeline.

use super::*;
use ash::nv;

const REQUIRED: [&CStr; 5] = [
    khr::acceleration_structure::NAME,
    khr::deferred_host_operations::NAME,
    khr::ray_tracing_pipeline::NAME,
    khr::ray_tracing_position_fetch::NAME,
    khr::ray_query::NAME,
];

const SER: &CStr = c"VK_EXT_ray_tracing_invocation_reorder";

// The EXT and NV feature structs have the same fields and layout. Ash's Vulkan
// 1.3.281 bindings predate EXT; use its NV layout with the Khronos EXT sType.
type ReorderFeatures = vk::PhysicalDeviceRayTracingInvocationReorderFeaturesNV<'static>;

fn ext_reorder() -> ReorderFeatures {
    ReorderFeatures {
        s_type: vk::StructureType::from_raw(1_000_581_000),
        ..Default::default()
    }
}

#[derive(Debug, Default)]
pub(super) struct ExtraFeatures {
    micromap: Option<vk::PhysicalDeviceOpacityMicromapFeaturesEXT<'static>>,
    reorder: Option<ReorderFeatures>,
    present_id: Option<vk::PhysicalDevicePresentIdFeaturesKHR<'static>>,
    mutable_descriptors: Option<vk::PhysicalDeviceMutableDescriptorTypeFeaturesEXT<'static>>,
}

impl ExtraFeatures {
    pub(super) fn add_to_device_create<'a>(
        &'a mut self,
        mut info: vk::DeviceCreateInfo<'a>,
    ) -> vk::DeviceCreateInfo<'a> {
        if let Some(features) = self.micromap.as_mut() {
            info = info.push_next(features);
        }
        if let Some(features) = self.reorder.as_mut() {
            info = info.push_next(features);
        }
        if let Some(features) = self.present_id.as_mut() {
            info = info.push_next(features);
        }
        if let Some(features) = self.mutable_descriptors.as_mut() {
            info = info.push_next(features);
        }
        info
    }
}

pub(super) fn enable(
    adapter: &super::super::Adapter,
    enabled: &mut PhysicalDeviceFeatures,
    extensions: &mut Vec<&'static CStr>,
) {
    if std::env::var_os("CAUSTICA_VULKAN").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }

    let caps = &adapter.phd_capabilities;
    let supports = |name| caps.supports_extension(name);
    if caps.device_api_version < vk::API_VERSION_1_3 || !REQUIRED.into_iter().all(supports) {
        log::warn!("Caustica: this Vulkan adapter lacks the original ray tracing extensions");
        return;
    }

    let mut indexing = vk::PhysicalDeviceDescriptorIndexingFeatures::default();
    let mut addresses = vk::PhysicalDeviceBufferDeviceAddressFeatures::default();
    let mut accel = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
    let mut pipeline = vk::PhysicalDeviceRayTracingPipelineFeaturesKHR::default();
    let mut positions = vk::PhysicalDeviceRayTracingPositionFetchFeaturesKHR::default();
    let mut query = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
    let mut int8 = vk::PhysicalDeviceShaderFloat16Int8Features::default();
    let mut micromap = vk::PhysicalDeviceOpacityMicromapFeaturesEXT::default();
    let mut reorder = ext_reorder();
    let mut present_id = vk::PhysicalDevicePresentIdFeaturesKHR::default();
    let mut mutable = vk::PhysicalDeviceMutableDescriptorTypeFeaturesEXT::default();
    let core = {
        let mut available = vk::PhysicalDeviceFeatures2::default()
            .push_next(&mut indexing)
            .push_next(&mut addresses)
            .push_next(&mut accel)
            .push_next(&mut pipeline)
            .push_next(&mut positions)
            .push_next(&mut query)
            .push_next(&mut int8);
        if supports(ext::opacity_micromap::NAME) {
            available = available.push_next(&mut micromap);
        }
        if supports(SER) {
            available = available.push_next(&mut reorder);
        }
        if supports(nv::low_latency2::NAME) && supports(khr::present_id::NAME) {
            available = available.push_next(&mut present_id);
        }
        if cfg!(target_os = "windows") && supports(ext::mutable_descriptor_type::NAME) {
            available = available.push_next(&mut mutable);
        }
        // The physical device belongs to this instance and all chained structs live through the call.
        unsafe {
            adapter
                .instance
                .raw
                .get_physical_device_features2(adapter.raw, &mut available);
        }
        available.features
    };

    if [
        core.shader_int64,
        indexing.runtime_descriptor_array,
        indexing.shader_sampled_image_array_non_uniform_indexing,
        indexing.descriptor_binding_partially_bound,
        indexing.descriptor_binding_sampled_image_update_after_bind,
        addresses.buffer_device_address,
        accel.acceleration_structure,
        pipeline.ray_tracing_pipeline,
        positions.ray_tracing_position_fetch,
        query.ray_query,
    ]
    .contains(&vk::FALSE)
    {
        log::warn!("Caustica: this Vulkan adapter lacks the original ray tracing feature bits");
        return;
    }

    let has_swapchain = extensions.contains(&khr::swapchain::NAME);
    let mut add = |name: &'static CStr| {
        if !extensions.contains(&name) {
            extensions.push(name);
        }
    };
    for extension in REQUIRED {
        add(extension);
    }
    enabled.core.shader_int64 = vk::TRUE;
    enabled.core.wide_lines |= core.wide_lines;
    enabled.core.shader_storage_image_extended_formats |=
        core.shader_storage_image_extended_formats;
    let indexing = enabled
        .descriptor_indexing
        .get_or_insert_with(Default::default);
    indexing.runtime_descriptor_array = vk::TRUE;
    indexing.shader_sampled_image_array_non_uniform_indexing = vk::TRUE;
    indexing.descriptor_binding_partially_bound = vk::TRUE;
    indexing.descriptor_binding_sampled_image_update_after_bind = vk::TRUE;
    enabled
        .buffer_device_address
        .get_or_insert_with(Default::default)
        .buffer_device_address = vk::TRUE;
    enabled
        .acceleration_structure
        .get_or_insert_with(Default::default)
        .acceleration_structure = vk::TRUE;
    enabled
        .ray_tracing_pipeline
        .get_or_insert_with(Default::default)
        .ray_tracing_pipeline = vk::TRUE;
    enabled
        .position_fetch
        .get_or_insert_with(Default::default)
        .ray_tracing_position_fetch = vk::TRUE;
    enabled
        .ray_query
        .get_or_insert_with(Default::default)
        .ray_query = vk::TRUE;

    // Enable the aliases only when advertised. Caustica uses the Vulkan 1.2
    // core buffer-address entry point even on drivers that omit the KHR name.
    if supports(khr::buffer_device_address::NAME) {
        add(khr::buffer_device_address::NAME);
    }
    if micromap.micromap == vk::TRUE && supports(ext::opacity_micromap::NAME) {
        add(ext::opacity_micromap::NAME);
        enabled.caustica.micromap =
            Some(vk::PhysicalDeviceOpacityMicromapFeaturesEXT::default().micromap(true));
    }
    if reorder.ray_tracing_invocation_reorder == vk::TRUE && supports(SER) {
        add(SER);
        enabled.caustica.reorder = Some(ext_reorder().ray_tracing_invocation_reorder(true));
    }
    if supports(nv::low_latency2::NAME) && has_swapchain {
        add(nv::low_latency2::NAME);
        if present_id.present_id == vk::TRUE && supports(khr::present_id::NAME) {
            add(khr::present_id::NAME);
            enabled.caustica.present_id =
                Some(vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true));
        }
    }
    if cfg!(target_os = "windows")
        && mutable.mutable_descriptor_type == vk::TRUE
        && core.shader_storage_image_write_without_format == vk::TRUE
    {
        add(ext::mutable_descriptor_type::NAME);
        enabled.caustica.mutable_descriptors = Some(
            vk::PhysicalDeviceMutableDescriptorTypeFeaturesEXT::default()
                .mutable_descriptor_type(true),
        );
        enabled.core.shader_storage_image_write_without_format = vk::TRUE;
        enabled
            .shader_float16_int8
            .get_or_insert_with(Default::default)
            .shader_int8 |= int8.shader_int8;
    }
    log::info!("Caustica: enabled the Vulkan features for the original ray tracing pipeline");
}
