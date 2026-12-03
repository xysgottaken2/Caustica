// SPDX-License-Identifier: LGPL-3.0-or-later

use crate::pipeline::Error;
use ash::{Device, util::read_spv, vk};
use std::{io, path::Path};

/// A compute shader whose resources are all storage images in one set, with
/// consecutive bindings. A set can be updated after its prior submission retires.
pub struct Compute {
    device: Device,
    descriptor_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    pipeline: vk::Pipeline,
    image_count: u32,
    push_size: u32,
}

impl Compute {
    /// # Safety
    /// The device must stay live until this object and all of its submissions retire.
    pub unsafe fn new(
        device: &Device,
        directory: &Path,
        file: &'static str,
        image_count: u32,
        push_size: u32,
    ) -> Result<Self, Error> {
        let mut result = Self {
            device: device.clone(),
            descriptor_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            pipeline: vk::Pipeline::null(),
            image_count,
            push_size,
        };
        let bindings: Vec<_> = (0..image_count)
            .map(|i| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(i)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            })
            .collect();
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::STORAGE_IMAGE)
            .descriptor_count(image_count)];
        let push = [vk::PushConstantRange::default()
            .size(push_size)
            .stage_flags(vk::ShaderStageFlags::COMPUTE)];
        let push: &[_] = if push_size == 0 { &[] } else { &push };
        let error = |source| Error::Shader { name: file, source };
        let code = read_spv(&mut io::BufReader::new(
            std::fs::File::open(directory.join(file)).map_err(error)?,
        ))
        .map_err(error)?;
        unsafe {
            result.descriptor_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            result.pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(1)
                    .pool_sizes(&sizes),
                None,
            )?;
            let layouts = [result.descriptor_layout];
            result.set = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(result.pool)
                    .set_layouts(&layouts),
            )?[0];
            result.layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&layouts)
                    .push_constant_ranges(push),
                None,
            )?;
            let shader = device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .name(c"main")
                .module(shader)
                .stage(vk::ShaderStageFlags::COMPUTE);
            let pipelines = device.create_compute_pipelines(
                vk::PipelineCache::null(),
                &[vk::ComputePipelineCreateInfo::default()
                    .stage(stage)
                    .layout(result.layout)],
                None,
            );
            device.destroy_shader_module(shader, None);
            match pipelines {
                Ok(pipelines) => result.pipeline = pipelines[0],
                Err((pipelines, error)) => {
                    for pipeline in pipelines.into_iter().filter(|p| *p != vk::Pipeline::null()) {
                        device.destroy_pipeline(pipeline, None);
                    }
                    return Err(error.into());
                }
            }
        }
        Ok(result)
    }

    /// # Safety
    /// Prior GPU work using the set must have retired. Each view must be live
    /// and match the shader's declared format when the dispatch executes.
    pub unsafe fn images(&mut self, views: &[vk::ImageView]) {
        assert_eq!(views.len(), self.image_count as usize);
        let infos: Vec<_> = views
            .iter()
            .map(|&view| {
                vk::DescriptorImageInfo::default()
                    .image_view(view)
                    .image_layout(vk::ImageLayout::GENERAL)
            })
            .collect();
        let writes: Vec<_> = infos
            .iter()
            .enumerate()
            .map(|(i, info)| {
                vk::WriteDescriptorSet::default()
                    .dst_set(self.set)
                    .dst_binding(i as u32)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(info))
            })
            .collect();
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
    }

    /// # Safety
    /// Record outside a render pass on this device. Synchronize shader access
    /// to the bound resources and keep them alive through GPU completion.
    pub unsafe fn dispatch(&self, command: vk::CommandBuffer, push: &[u8], groups: [u32; 2]) {
        assert_eq!(push.len(), self.push_size as usize);
        unsafe {
            self.device
                .cmd_bind_pipeline(command, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            self.device.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::COMPUTE,
                self.layout,
                0,
                &[self.set],
                &[],
            );
            if !push.is_empty() {
                self.device.cmd_push_constants(
                    command,
                    self.layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    push,
                );
            }
            self.device.cmd_dispatch(command, groups[0], groups[1], 1);
        }
    }
}

impl Drop for Compute {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device
                .destroy_descriptor_set_layout(self.descriptor_layout, None);
        }
    }
}
