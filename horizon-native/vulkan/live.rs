// SPDX-License-Identifier: LGPL-3.0-or-later
//! Native Vulkan rendering on Horizon's existing wgpu device and queue.

use std::{collections::BTreeMap, error::Error, path::PathBuf, sync::Arc};

use ash::{Device, Instance, ext, khr, vk};
use caustica_horizon_core::{
    abi::{MaterialHeader, Section, WorldPush, WorldPushConstants},
    coverage::ReadyMask,
    terrain::PackedTerrain,
};
use caustica_horizon_vulkan::{
    accel::{Acceleration, AddressBuffer, PendingBuild},
    compute::Compute,
    pipeline::{FrameImages, RayPipeline, Raygen},
};
use wgpu::hal::api::Vulkan;

pub use caustica_horizon_core::scene::{Mesh, MeshKey, RawVertex, far_origin, near_origin};
pub use entities::EntityVertex;
mod entities;
mod material;
mod present;
mod upscale;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub type Meshes = BTreeMap<MeshKey, Arc<Mesh>>;

pub struct Frame {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
    pub fov: f32,
    pub camera: [f64; 3],
    pub entities: Vec<EntityVertex>,
    pub size: [u32; 2],
    pub distance: f32,
    pub sky: [f32; 4],
    pub sun: [f32; 3],
    pub moon: [f32; 3],
    pub moon_phase: f32,
    pub star_angle: f32,
    pub star_brightness: f32,
    pub sun_uv: [f32; 4],
    pub moon_uv: [f32; 4],
    pub rain: f32,
    pub thunder: f32,
    pub cloud_height: f32,
    pub cloud_color: [f32; 4],
    pub water_color: [f32; 3],
    pub underwater: bool,
    pub dimension: u32,
    pub held_light: f32,
    pub time: f32,
}

pub struct AtlasInput<'a> {
    pub sprites: &'a [u8],
    pub sprite_size: u32,
    pub names: Vec<Option<&'a str>>,
    pub normals: &'a [u8],
    pub specular: &'a [u8],
    pub pbr_size: u32,
    pub rgba: &'a [u8],
    pub extent: [u32; 2],
}

struct Resident {
    source: Arc<Mesh>,
    accel: Acceleration,
    _prim: AddressBuffer,
    _uv: AddressBuffer,
    section: Section,
}

pub struct LiveRenderer {
    instance: Instance,
    raw: Device,
    physical: vk::PhysicalDevice,
    memory: vk::PhysicalDeviceMemoryProperties,
    pipeline: RayPipeline,
    display: Compute,
    atlas: material::Atlas,
    materials: AddressBuffer,
    entity_material: u32,
    targets: Option<Targets>,
    upscaler: Option<upscale::Upscaler>,
    frame_time: std::time::Instant,
    present: present::Present,
    residents: BTreeMap<MeshKey, Resident>,
    previous: Option<Frame>,
    serial: u32,
    // Keep Vulkan device and instance alive through all dependent destructors.
    device: wgpu::Device,
}

impl LiveRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, input: AtlasInput<'_>) -> Result<Self> {
        let shader_dir = PathBuf::from(
            std::env::var_os("CAUSTICA_SHADER_DIR").ok_or("CAUSTICA_SHADER_DIR is missing")?,
        );
        let hal = unsafe { device.as_hal::<Vulkan>() }.ok_or("Caustica needs a Vulkan device")?;
        let extensions = hal.enabled_device_extensions();
        if !extensions.contains(&khr::ray_tracing_pipeline::NAME) {
            return Err(
                "the Vulkan adapter could not enable Caustica's ray tracing features".into(),
            );
        }
        let instance = hal.shared_instance().raw_instance().clone();
        let physical = hal.raw_physical_device();
        let raw = hal.raw_device().clone();
        let ser = extensions.contains(&c"VK_EXT_ray_tracing_invocation_reorder");
        let omm = extensions.contains(&ext::opacity_micromap::NAME);
        drop(hal);
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let mut pipeline = unsafe {
            RayPipeline::new(&instance, physical, &raw, &shader_dir, 512, ser, omm, true)
        }?;
        let display = unsafe { Compute::new(&raw, &shader_dir, "display.comp.spv", 4, 32) }?;
        let mut atlas = material::Atlas::new(device, queue, &raw, input)?;
        let entity_atlas = sampled(&atlas.celestial_view, atlas.sampler)?;
        unsafe { pipeline.write_texture(0, 0, &entity_atlas) };
        for (i, (_, view)) in atlas.pages.iter().enumerate() {
            let binding = sampled(view, atlas.sampler)?;
            unsafe { pipeline.write_texture(i as u32 + 1, 0, &binding) };
        }
        let entity_material = u32::try_from(atlas.headers.len())?;
        atlas.headers.push(MaterialHeader {
            albedo_uv: [0., 0., 1., 1.],
            params: [0.8, 0., 1.5, 0.],
            ..Default::default()
        });
        let materials = upload(
            &raw,
            &memory,
            unsafe { bytes::<MaterialHeader>(&atlas.headers) },
            vk::BufferUsageFlags::STORAGE_BUFFER,
        )?;
        Ok(Self {
            instance,
            raw,
            physical,
            memory,
            pipeline,
            display,
            atlas,
            materials,
            entity_material,
            targets: None,
            upscaler: None,
            frame_time: std::time::Instant::now(),
            present: present::Present::default(),
            residents: BTreeMap::new(),
            previous: None,
            serial: 0,
            device: device.clone(),
        })
    }

    /// All scene commands finish before returning; Horizon can then composite
    /// their Vulkan output into the existing HUD and swapchain frame.
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        mut frame: Frame,
        meshes: &Meshes,
    ) -> Result<bool> {
        if meshes.is_empty() || frame.size.contains(&0) {
            return Ok(false);
        }
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        if self.targets.as_ref().is_none_or(|t| t.size != frame.size) {
            self.upscaler = None;
            if let Ok(mode) = std::env::var("CAUSTICA_UPSCALER")
                && mode != "off"
            {
                let mut setup =
                    self.device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("Caustica SDK startup"),
                        });
                let sdk = unsafe {
                    setup.as_hal_mut::<Vulkan, _, _>(|hal| {
                        let command = hal
                            .ok_or("missing Vulkan command encoder for SDK setup")?
                            .raw_handle();
                        upscale::Upscaler::new(
                            &mode,
                            &self.instance,
                            &self.raw,
                            self.physical,
                            command,
                            frame.size,
                        )
                    })
                };
                match sdk {
                    Ok(sdk) => {
                        let index = queue.submit([setup.finish()]);
                        self.device.poll(wgpu::PollType::Wait {
                            submission_index: Some(index),
                            timeout: None,
                        })?;
                        eprintln!(
                            "Caustica {mode} initialized at {}x{}",
                            sdk.size[0], sdk.size[1]
                        );
                        self.upscaler = Some(sdk);
                    }
                    Err(error) => eprintln!("Caustica {mode} startup failed: {error}"),
                }
            }
            let resolution = self.upscaler.as_ref().map(|sdk| sdk.size);
            self.targets = Some(Targets::new(&self.device, queue, frame.size, resolution)?);
            self.previous = None;
        }
        let targets = self.targets.as_ref().expect("frame targets");
        let now = std::time::Instant::now();
        let frame_ms = now.duration_since(self.frame_time).as_secs_f32() * 1000.0;
        self.frame_time = now;
        let render_size = targets.render_size;
        let jitter = if self.upscaler.is_some() {
            jitter(self.serial)
        } else {
            [0.0; 2]
        };
        // A staged mesh can be rebuilt after a block update once its old GPU
        // references have retired. Tile and section transforms stay camera-relative.
        self.residents.retain(|key, resident| {
            meshes
                .get(key)
                .is_some_and(|source| Arc::ptr_eq(source, &resident.source))
        });
        let mut scene = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Caustica ray tracing"),
            });
        scene.transition_resources(
            std::iter::empty(),
            targets
                .storage()
                .map(|image| transition(image, wgpu::TextureUses::STORAGE_READ_WRITE))
                .chain(
                    [&self.atlas.albedo, &self.atlas.celestial]
                        .map(|image| transition(image, wgpu::TextureUses::RESOURCE)),
                )
                .chain(
                    self.atlas
                        .pages
                        .iter()
                        .map(|(image, _)| transition(image, wgpu::TextureUses::RESOURCE)),
                ),
        );
        let raw_views = view_handles(&targets.views)?;
        let display_views = view_handles(&targets.display_views_wgpu)?;
        let atlas_binding = sampled(&self.atlas.albedo_view, self.atlas.sampler)?;
        let celestial = sampled(&self.atlas.celestial_view, self.atlas.sampler)?;
        let frame_images = FrameImages {
            storage: raw_views,
            block_atlas: atlas_binding,
            celestials: celestial,
        };
        let origin = frame.camera.map(|component| component.floor() as i64);
        let radius = f64::from(frame.distance.max(16.0)).min(10_000.0);
        let included = |key: MeshKey, mesh: &Mesh| {
            let horizontal = [0, 2].map(|axis| mesh.origin[axis] as f64 - frame.camera[axis]);
            let span = match key {
                MeshKey::Near(..) => 16.0,
                MeshKey::Far { level, .. } => 16.0 * 2.0f64.powi(i32::from(level)),
            };
            horizontal
                .into_iter()
                .all(|delta| delta < radius && delta + span > -radius)
        };
        // The HAL encoder is temporarily borrowed exclusively. The results
        // keep all Vulkan build and dispatch resources alive until Queue::submit retires.
        let recorded = unsafe {
            scene.as_hal_mut::<Vulkan, _, _>(|hal| -> Result<_> {
                let command = hal.ok_or("missing Vulkan command encoder")?.raw_handle();
                let builder = PendingBuild::new(&self.instance, self.physical, &self.raw)?;
                let mut temporary = Vec::new();
                for (key, mesh) in meshes {
                    if self.residents.contains_key(key) || !included(*key, mesh) {
                        continue;
                    }
                    let far = matches!(key, MeshKey::Far { .. });
                    let Some(packed) = PackedTerrain::new(mesh, &self.atlas.surfaces, far) else {
                        continue;
                    };
                    let input =
                        vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
                    let vertices =
                        upload(&self.raw, &self.memory, bytes(&packed.positions), input)?;
                    let indices = upload(&self.raw, &self.memory, bytes(&packed.indices), input)?;
                    let prim = upload(
                        &self.raw,
                        &self.memory,
                        bytes(&packed.primitives),
                        vk::BufferUsageFlags::STORAGE_BUFFER,
                    )?;
                    let uv = upload(
                        &self.raw,
                        &self.memory,
                        bytes(&packed.uvs),
                        vk::BufferUsageFlags::STORAGE_BUFFER,
                    )?;
                    let (accel, scratch) = builder.terrain(
                        command,
                        vertices.address,
                        indices.address,
                        u32::try_from(packed.positions.len())?,
                        packed.counts,
                        far,
                    )?;
                    let section = Section {
                        prim_addr: prim.address,
                        uv_addr: uv.address,
                        tri_base: packed.bases,
                    };
                    self.residents.insert(
                        *key,
                        Resident {
                            source: mesh.clone(),
                            accel,
                            _prim: prim,
                            _uv: uv,
                            section,
                        },
                    );
                    temporary.extend([vertices, indices, scratch]);
                }
                let mut instances = Vec::new();
                let mut sections = Vec::new();
                let mut ready = Vec::new();
                for (key, entry) in &self.residents {
                    if !included(*key, &entry.source) {
                        continue;
                    }
                    let index = u32::try_from(sections.len())?;
                    if index >= 0x0040_0000 {
                        return Err("terrain instance table too large".into());
                    }
                    let offset: [f32; 3] =
                        std::array::from_fn(|i| (entry.source.origin[i] - origin[i]) as f32);
                    encode_instance(&mut instances, offset, index, 0, entry.accel.address);
                    sections.push(entry.section);
                    if matches!(key, MeshKey::Near(..)) {
                        ready.push(entry.source.origin);
                    }
                }
                if instances.is_empty() {
                    return Ok(None);
                }
                let entity = entities::build(
                    &self.raw,
                    &self.memory,
                    &builder,
                    command,
                    &frame.entities,
                    self.entity_material,
                )?;
                let entity_table = if let Some(entity) = &entity {
                    let camera_offset = std::array::from_fn(|axis| {
                        (frame.camera[axis] - origin[axis] as f64) as f32
                    });
                    encode_instance(
                        &mut instances,
                        camera_offset,
                        0x80_0000,
                        8,
                        entity.blas.address,
                    );
                    Some(upload(
                        &self.raw,
                        &self.memory,
                        bytes(std::slice::from_ref(&entity.geometry)),
                        vk::BufferUsageFlags::STORAGE_BUFFER,
                    )?)
                } else {
                    None
                };
                let instance_buffer = upload(
                    &self.raw,
                    &self.memory,
                    &instances,
                    vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR,
                )?;
                let build_stage = vk::PipelineStageFlags::ACCELERATION_STRUCTURE_BUILD_KHR;
                let ray = vk::PipelineStageFlags::RAY_TRACING_SHADER_KHR;
                let compute = vk::PipelineStageFlags::COMPUTE_SHADER;
                let as_write = vk::AccessFlags::ACCELERATION_STRUCTURE_WRITE_KHR;
                let as_read = vk::AccessFlags::ACCELERATION_STRUCTURE_READ_KHR;
                barrier(
                    &self.raw,
                    command,
                    build_stage,
                    build_stage,
                    as_write,
                    as_read,
                );
                let (tlas, scratch) = builder.top_level(
                    command,
                    instance_buffer.address,
                    u32::try_from(instances.len() / 64)?,
                )?;
                let table = upload(
                    &self.raw,
                    &self.memory,
                    bytes(&sections),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?;
                let mask = make_mask(ready, origin)
                    .map(|mask| {
                        upload(
                            &self.raw,
                            &self.memory,
                            bytes(mask.words()),
                            vk::BufferUsageFlags::STORAGE_BUFFER,
                        )
                    })
                    .transpose()?;
                let mut push_data = world_push(&frame, self.previous.as_ref(), origin, self.serial);
                push_data.jitter = jitter;
                let world = upload(
                    &self.raw,
                    &self.memory,
                    bytes(std::slice::from_ref(&push_data)),
                    vk::BufferUsageFlags::STORAGE_BUFFER,
                )?;
                let push = WorldPushConstants {
                    world_push_addr: world.address,
                    table_addr: table.address,
                    entity_table_addr: entity_table.as_ref().map_or(0, |table| table.address),
                    dh_ready_mask_addr: mask.as_ref().map_or(0, |mask| mask.address),
                    material_table_addr: self.materials.address,
                    path_queue_addr: targets.paths.address,
                    frame_index: self.serial,
                    ..Default::default()
                };
                self.pipeline.write_frame(0, tlas.handle, &frame_images);
                barrier(&self.raw, command, build_stage, ray, as_write, as_read);
                self.pipeline
                    .trace(command, 0, Raygen::Primary, render_size, &push);
                let write = vk::AccessFlags::SHADER_WRITE;
                let read = vk::AccessFlags::SHADER_READ;
                barrier(&self.raw, command, ray, ray, write, read | write);
                self.pipeline
                    .trace(command, 0, Raygen::Indirect, render_size, &push);
                let radiance = if let (Some(sdk), Some((output, view))) =
                    (&self.upscaler, &targets.upscaled)
                {
                    barrier(
                        &self.raw,
                        command,
                        ray,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        write,
                        read | write,
                    );
                    let image = |index| render_image(&targets.images[index], raw_views[index]);
                    let output = render_image(output, view_handles(&[view.clone()])?[0])?;
                    let mut view = frame.view;
                    let mut projection = frame.projection;
                    sdk.record(
                        command,
                        upscale::Inputs {
                            color: image(0)?,
                            depth: image(3)?,
                            motion: image(4)?,
                            diffuse: image(2)?,
                            specular: image(5)?,
                            normal: image(1)?,
                            specular_motion: image(6)?,
                            output,
                            jitter,
                            frame_ms,
                            fov: frame.fov,
                            reset: self.previous.is_none(),
                            view: &mut view,
                            projection: &mut projection,
                        },
                    )?;
                    barrier(
                        &self.raw,
                        command,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        compute,
                        write,
                        read,
                    );
                    output.view
                } else {
                    barrier(&self.raw, command, ray, compute, write, read);
                    raw_views[0]
                };
                let display_push = [
                    0u32,
                    200.0f32.to_bits(),
                    5.0f32.to_bits(),
                    0,
                    0,
                    1.0f32.to_bits(),
                    1.0f32.to_bits(),
                    1.0f32.to_bits(),
                ];
                self.display.images(&[
                    display_views[0],
                    radiance,
                    display_views[1],
                    display_views[2],
                ]);
                self.display.dispatch(
                    command,
                    bytes(&display_push),
                    frame.size.map(|size| size.div_ceil(16)),
                );
                temporary.extend([instance_buffer, scratch, table, world]);
                temporary.extend(mask);
                temporary.extend(entity_table);
                Ok(Some((tlas, temporary, entity)))
            })
        };
        let recorded = match recorded {
            Ok(recorded) => recorded,
            Err(error) => {
                // Failed recording was never submitted. Newly allocated BLAS
                // handles therefore do not describe built geometry yet.
                self.residents.clear();
                return Err(error);
            }
        };
        let Some(submission_resources) = recorded else {
            return Ok(false);
        };
        let index = queue.submit([scene.finish()]);
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        drop(submission_resources);
        self.present.draw(
            &self.device,
            encoder,
            view,
            format,
            &targets.display_views_wgpu[0],
        );
        if self.serial == 0 || std::env::var_os("CAUSTICA_TRACE_FRAMES").is_some() {
            let lod = self
                .residents
                .keys()
                .filter(|key| matches!(key, MeshKey::Far { .. }))
                .count();
            eprintln!(
                "Caustica world frame {}: {} near sections, {} LOD tiles, {} entity vertices at {}x{}",
                self.serial,
                self.residents.len() - lod,
                lod,
                frame.entities.len(),
                render_size[0],
                render_size[1],
            );
        }
        self.serial = self.serial.wrapping_add(1);
        frame.entities = Vec::new();
        self.previous = Some(frame);
        Ok(true)
    }
}

struct Targets {
    size: [u32; 2],
    render_size: [u32; 2],
    images: [wgpu::Texture; 10],
    views: [wgpu::TextureView; 10],
    display: [wgpu::Texture; 3],
    display_views_wgpu: [wgpu::TextureView; 3],
    upscaled: Option<(wgpu::Texture, wgpu::TextureView)>,
    paths: AddressBuffer,
}

impl Targets {
    fn new(
        owner: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        scaled: Option<[u32; 2]>,
    ) -> Result<Self> {
        use wgpu::TextureFormat::{R32Float as R, Rg16Float as RG, Rgba16Float as RGBA};
        let render_size = scaled.unwrap_or(size);
        let images = [RGBA, RGBA, RGBA, R, RG, RGBA, RG, R, RGBA, RGBA]
            .map(|format| texture(owner, render_size, format));
        let views = images
            .each_ref()
            .map(|texture| texture.create_view(&Default::default()));
        let display = [
            texture(owner, size, wgpu::TextureFormat::Rgba8Unorm),
            texture(owner, [1, 1], R),
            texture(owner, size, RGBA),
        ];
        let display_views_wgpu = display
            .each_ref()
            .map(|texture| texture.create_view(&Default::default()));
        let upscaled = scaled.map(|_| {
            let image = texture(owner, size, RGBA);
            let view = image.create_view(&Default::default());
            (image, view)
        });
        queue.write_texture(
            display[1].as_image_copy(),
            &1.0f32.to_le_bytes(),
            Default::default(),
            display[1].size(),
        );
        let hal = unsafe { owner.as_hal::<Vulkan>() }.ok_or("missing Vulkan device")?;
        let memory = unsafe {
            hal.shared_instance()
                .raw_instance()
                .get_physical_device_memory_properties(hal.raw_physical_device())
        };
        let path_size = u64::from(render_size[0]) * u64::from(render_size[1]) * 2 * 48;
        let paths = unsafe {
            AddressBuffer::new(
                hal.raw_device(),
                &memory,
                path_size,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
            )
        }?;
        Ok(Self {
            size,
            render_size,
            images,
            views,
            display,
            display_views_wgpu,
            upscaled,
            paths,
        })
    }

    fn storage(&self) -> impl Iterator<Item = &wgpu::Texture> {
        self.images
            .iter()
            .chain(&self.display)
            .chain(self.upscaled.iter().map(|entry| &entry.0))
    }
}

fn texture(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Caustica render image"),
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn extent(size: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    }
}

fn transition(
    texture: &wgpu::Texture,
    state: wgpu::TextureUses,
) -> wgpu::TextureTransition<&wgpu::Texture> {
    wgpu::TextureTransition {
        texture,
        state,
        selector: None,
    }
}

fn render_image(texture: &wgpu::Texture, view: vk::ImageView) -> Result<upscale::Image> {
    let hal =
        unsafe { texture.as_hal::<Vulkan>() }.ok_or("Caustica needs a Vulkan render image")?;
    let format = match texture.format() {
        wgpu::TextureFormat::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        wgpu::TextureFormat::Rg16Float => vk::Format::R16G16_SFLOAT,
        wgpu::TextureFormat::R32Float => vk::Format::R32_SFLOAT,
        _ => return Err("upscaler input image format does not match Caustica's shader ABI".into()),
    };
    Ok(upscale::Image {
        image: unsafe { hal.raw_handle() },
        view,
        format,
        size: [texture.width(), texture.height()],
    })
}

fn view_handles<const N: usize>(views: &[wgpu::TextureView; N]) -> Result<[vk::ImageView; N]> {
    let mut handles = [vk::ImageView::null(); N];
    for (view, handle) in views.iter().zip(&mut handles) {
        let hal = unsafe { view.as_hal::<Vulkan>() }.ok_or("Caustica needs a Vulkan image view")?;
        *handle = unsafe { hal.raw_handle() };
    }
    Ok(handles)
}

fn sampled(view: &wgpu::TextureView, sampler: vk::Sampler) -> Result<vk::DescriptorImageInfo> {
    let handle =
        unsafe { view.as_hal::<Vulkan>() }.ok_or("Caustica needs a Vulkan sampled image")?;
    Ok(vk::DescriptorImageInfo::default()
        .image_view(unsafe { handle.raw_handle() })
        .sampler(sampler)
        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL))
}

unsafe fn bytes<T>(values: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

fn upload(
    device: &Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    bytes: &[u8],
    usage: vk::BufferUsageFlags,
) -> Result<AddressBuffer> {
    let mut buffer = unsafe {
        AddressBuffer::new(
            device,
            memory,
            bytes.len() as u64,
            usage,
            vk::MemoryPropertyFlags::HOST_VISIBLE,
        )
    }?;
    unsafe { buffer.upload(0, bytes) }?;
    Ok(buffer)
}

unsafe fn barrier(
    device: &Device,
    command: vk::CommandBuffer,
    source: vk::PipelineStageFlags,
    target: vk::PipelineStageFlags,
    src: vk::AccessFlags,
    dst: vk::AccessFlags,
) {
    let memory = vk::MemoryBarrier::default()
        .src_access_mask(src)
        .dst_access_mask(dst);
    unsafe {
        device.cmd_pipeline_barrier(
            command,
            source,
            target,
            vk::DependencyFlags::empty(),
            &[memory],
            &[],
            &[],
        )
    };
}

fn encode_instance(out: &mut Vec<u8>, translation: [f32; 3], index: u32, sbt: u32, address: u64) {
    let [x, y, z] = translation;
    let transform = [1.0f32, 0.0, 0.0, x, 0.0, 1.0, 0.0, y, 0.0, 0.0, 1.0, z];
    out.extend(transform.into_iter().flat_map(f32::to_le_bytes));
    out.extend(((0xf7u32 << 24) | index).to_le_bytes());
    out.extend(sbt.to_le_bytes());
    out.extend(address.to_le_bytes());
}

fn make_mask(ready: Vec<[i64; 3]>, origin: [i64; 3]) -> Option<ReadyMask> {
    let first = *ready.first()?;
    let (mut lo, mut hi) = (first, first);
    for section in &ready {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(section[axis]);
            hi[axis] = hi[axis].max(section[axis]);
        }
    }
    let size = std::array::from_fn(|axis| ((hi[axis] - lo[axis]) / 16 + 1) as u32);
    let mut mask = ReadyMask::new(lo, size, origin, 16 * 1024 * 1024)?;
    for section in ready {
        mask.publish(section);
    }
    Some(mask)
}

fn world_push(frame: &Frame, previous: Option<&Frame>, origin: [i64; 3], serial: u32) -> WorldPush {
    let previous = previous.unwrap_or(frame);
    let mut world = WorldPush::default();
    world.inv_view_proj = frame.inv_view_proj;
    world.cur_view_proj = frame.view_proj;
    world.prev_view_proj = previous.view_proj;
    world.cam_offset =
        std::array::from_fn(|axis| (frame.camera[axis] - origin[axis] as f64) as f32);
    world.cam_delta =
        std::array::from_fn(|axis| (frame.camera[axis] - previous.camera[axis]) as f32);
    world.frame_index = serial;
    world.spp = 1;
    world.max_bounces = 4;
    world.flags = 16 | u32::from(frame.underwater);
    world.dimension = frame.dimension;
    world.sun_dir = [
        frame.sun[0],
        frame.sun[1],
        frame.sun[2],
        smooth(-0.08, 0.10, frame.sun[1]),
    ];
    world.moon_dir = [
        frame.moon[0],
        frame.moon[1],
        frame.moon[2],
        frame.moon_phase,
    ];
    let sun = frame.sun[1] > -0.05;
    let direction = if sun { frame.sun } else { frame.moon };
    let scale = (1.0 - 0.7 * frame.rain) * (1.0 - 0.7 * frame.thunder);
    let power = if frame.dimension != 0 {
        0.0
    } else if sun {
        5.0
    } else {
        0.025
    };
    world.light_dir = [direction[0], direction[1], direction[2], 0.00465];
    world.light_radiance = [
        power * scale,
        power * scale,
        power * scale,
        frame.star_brightness,
    ];
    world.celestial = [1., 0., 0., frame.star_angle];
    world.sun_uv = frame.sun_uv;
    world.moon_uv = frame.moon_uv;
    world.weather = [frame.rain, frame.thunder, scale, scale];
    world.cloud_color = frame.cloud_color;
    world.clouds = [0.5, 0.85, 0.6, frame.cloud_height - frame.camera[1] as f32];
    world.cloud_anchor = [
        frame.camera[0] as f32 % 8192.,
        frame.camera[2] as f32 % 8192.,
        4.,
        frame.distance,
    ];
    world.cloud_shape = [4., 16., frame.time % 8192., 0.];
    world.water_params = [
        frame.water_color[0],
        frame.water_color[1],
        frame.water_color[2],
        frame.time,
    ];
    world.water_anchor = [
        origin[0].rem_euclid(8192) as f32,
        origin[2].rem_euclid(8192) as f32,
        previous.time,
        0.,
    ];
    world.water_opacity = [0., 1., 1., 7.];
    world.feature_flags = 1 | 8 | 16 | 128;
    world.parallax_params = [0.04, 32.0, 0.0, 32.0];
    world.hand_light = [
        world.cam_offset[0],
        world.cam_offset[1] - 0.2,
        world.cam_offset[2],
        frame.held_light,
    ];
    world.hand_light_color = [1., 0.66, 0.34, 0.];
    world.light_scales = [1., 1., 0., 0.];
    world
}

fn smooth(min: f32, max: f32, value: f32) -> f32 {
    let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn jitter(serial: u32) -> [f32; 2] {
    let phase = serial % 32 + 1;
    [2, 3].map(|base| {
        let (mut index, mut place, mut value) = (phase, 1.0f32, 0.0);
        while index != 0 {
            place /= base as f32;
            value += place * (index % base) as f32;
            index /= base;
        }
        value - 0.5
    })
}
