// SPDX-License-Identifier: LGPL-3.0-or-later

use super::{AtlasInput, Result, extent};
use ash::{Device, vk};
use caustica_horizon_core::{
    abi::MaterialHeader,
    terrain::{MATERIAL_DIELECTRIC, MATERIAL_OPAQUE, MATERIAL_WATER, Surface, srgb_to_linear},
};

pub struct Atlas {
    pub albedo: wgpu::Texture,
    pub albedo_view: wgpu::TextureView,
    pub celestial: wgpu::Texture,
    pub celestial_view: wgpu::TextureView,
    pub sampler: vk::Sampler,
    pub headers: Vec<MaterialHeader>,
    pub surfaces: Vec<Surface>,
    raw: Device,
}

impl Atlas {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        raw: &Device,
        input: AtlasInput<'_>,
    ) -> Result<Self> {
        let size = input.sprite_size;
        if size == 0 {
            return Err("the block sprite array has no tile size".into());
        }
        let texels_per_tile = usize::try_from(u64::from(size) * u64::from(size))?;
        let bytes_per_tile = texels_per_tile * 4;
        let count = input.sprites.len() / bytes_per_tile;
        if count == 0 || input.sprites.len() % bytes_per_tile != 0 {
            return Err("invalid block sprite array".into());
        }
        // A power-of-two grid keeps each layer's mip isolated from the next.
        let tile = size
            .checked_mul(2)
            .ok_or("tile size overflow")?
            .next_power_of_two();
        let columns = (count.isqrt() + usize::from(count.isqrt().pow(2) < count)) as u32;
        let dim = [columns * tile, (count as u32).div_ceil(columns) * tile];
        if dim
            .into_iter()
            .any(|dim| dim > device.limits().max_texture_dimension_2d)
        {
            return Err(
                "Caustica's full-resolution block atlas exceeds the Vulkan device limit".into(),
            );
        }
        let mip_count = size.ilog2() + 1;
        let albedo = sampled_texture(device, dim, mip_count, "Caustica block albedo");
        let mut headers = Vec::with_capacity(count);
        let mut surfaces = Vec::with_capacity(count);
        let inset = (tile - size) / 2;
        for (index, sprite) in input.sprites.chunks_exact(bytes_per_tile).enumerate() {
            let name = input.names.get(index).and_then(|n| *n).unwrap_or("");
            let index = index as u32;
            let x = index % columns * tile + inset;
            let y = index / columns * tile + inset;
            let rect = [
                x as f32 / dim[0] as f32,
                y as f32 / dim[1] as f32,
                size as f32 / dim[0] as f32,
                size as f32 / dim[1] as f32,
            ];
            let (surface, header) = material(name, rect, sprite);
            surfaces.push(surface);
            headers.push(header);
        }
        let mut tiles = input.sprites.to_vec();
        let mut previous = size;
        for mip in 0..mip_count {
            let cell = (tile >> mip).max(1);
            let side = (size >> mip).max(1);
            if mip != 0 {
                tiles = downsample(&tiles, previous, side);
            }
            previous = side;
            let buf_size = dim.map(|side| (side >> mip).max(1));
            let mut pixels = vec![0u8; (buf_size[0] as usize) * (buf_size[1] as usize) * 4];
            let pad = ((tile - size) / 2) >> mip;
            let width = buf_size[0] as usize * 4;
            let cell = cell as usize;
            let side = side as usize;
            for (layer, source) in tiles.chunks_exact(side * side * 4).enumerate() {
                let ox = layer % columns as usize * cell;
                let oy = layer / columns as usize * cell;
                for y in 0..cell {
                    let sy = y.saturating_sub(pad as usize).min(side - 1);
                    for x in 0..cell {
                        let sx = x.saturating_sub(pad as usize).min(side - 1);
                        let at = (oy + y) * width + (ox + x) * 4;
                        let from = (sy * side + sx) * 4;
                        pixels[at..at + 4].copy_from_slice(&source[from..from + 4]);
                    }
                }
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &albedo,
                    mip_level: mip,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(buf_size[0] * 4),
                    rows_per_image: Some(buf_size[1]),
                },
                extent(buf_size),
            );
        }
        let celestial = sampled_texture(device, input.extent, 1, "Caustica celestial atlas");
        queue.write_texture(
            celestial.as_image_copy(),
            input.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(input.extent[0] * 4),
                rows_per_image: Some(input.extent[1]),
            },
            extent(input.extent),
        );
        let spec = vk::SamplerCreateInfo::default()
            .min_filter(vk::Filter::LINEAR)
            .mag_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .max_lod((mip_count - 1) as f32)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = unsafe { raw.create_sampler(&spec, None) }?;
        Ok(Self {
            albedo_view: albedo.create_view(&Default::default()),
            albedo,
            celestial_view: celestial.create_view(&Default::default()),
            celestial,
            headers,
            surfaces,
            sampler,
            raw: raw.clone(),
        })
    }
}

impl Drop for Atlas {
    fn drop(&mut self) {
        unsafe { self.raw.destroy_sampler(self.sampler, None) };
    }
}

fn sampled_texture(
    device: &wgpu::Device,
    size: [u32; 2],
    mip_level_count: u32,
    label: &str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(size),
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn downsample(tiles: &[u8], old: u32, size: u32) -> Vec<u8> {
    let old = old as usize;
    let size = size as usize;
    let mut out = Vec::with_capacity(tiles.len() / 4);
    for source in tiles.chunks_exact(old * old * 4) {
        for y in 0..size {
            for x in 0..size {
                let start = (y * 2 * old + x * 2) * 4;
                for channel in 0..4 {
                    let total: u32 = [0, 4, old * 4, old * 4 + 4]
                        .into_iter()
                        .map(|off| u32::from(source[start + channel + off]))
                        .sum();
                    out.push(((total + 2) / 4) as u8);
                }
            }
        }
    }
    out
}

fn material(name: &str, rect: [f32; 4], texels: &[u8]) -> (Surface, MaterialHeader) {
    let model = if name.ends_with("water_still") || name.ends_with("water_flow") {
        MATERIAL_WATER
    } else if name.ends_with("glass") || name.ends_with("ice") || name.contains("stained_glass") {
        MATERIAL_DIELECTRIC
    } else {
        MATERIAL_OPAQUE
    };
    let mut average = [0.0; 4];
    let count = texels.len() / 4;
    for pixel in texels.chunks_exact(4) {
        for axis in 0..3 {
            average[axis] += srgb_to_linear(f32::from(pixel[axis]) / 255.0);
        }
        average[3] += f32::from(pixel[3]) / 255.0;
    }
    average.iter_mut().for_each(|lane| *lane /= count as f32);
    let parameters = match model {
        MATERIAL_WATER => [0.025, 0., 1.333, 1.],
        MATERIAL_DIELECTRIC => [0.07, 0., 1.5, 1.],
        _ => [0.8, 0., 1.5, 0.],
    };
    let biome_tint = [
        "leaves",
        "grass_block_top",
        "short_grass",
        "tall_grass",
        "vine",
        "water",
        "lily_pad",
    ]
    .iter()
    .any(|part| name.contains(part));
    let emission = if [
        "torch",
        "lantern",
        "glowstone",
        "lava",
        "sea_lantern",
        "shroomlight",
        "froglight",
    ]
    .iter()
    .any(|part| name.contains(part))
    {
        1.0
    } else {
        0.0
    };
    let header = MaterialHeader {
        model,
        albedo_uv: [rect[0], rect[1], 1. / rect[2], 1. / rect[3]],
        params: parameters,
        average,
        ..Default::default()
    };
    (
        Surface {
            model,
            rect,
            emission,
            biome_tint,
        },
        header,
    )
}
