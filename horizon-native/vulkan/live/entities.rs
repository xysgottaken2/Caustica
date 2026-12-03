// SPDX-License-Identifier: LGPL-3.0-or-later

use super::{Result, bytes, upload};
use ash::{Device, vk};
use caustica_horizon_core::{
    abi::{EntityGeom, TerrainPrim},
    terrain::srgb_to_linear,
};
use caustica_horizon_vulkan::accel::{Acceleration, AddressBuffer, PendingBuild};

#[derive(Clone, Copy)]
pub struct EntityVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub rgba: u32,
}

pub struct EntityGpu {
    pub blas: Acceleration,
    pub geometry: EntityGeom,
    pub _inputs: Vec<AddressBuffer>,
}

pub unsafe fn build(
    device: &Device,
    memory: &vk::PhysicalDeviceMemoryProperties,
    builder: &PendingBuild<'_>,
    command: vk::CommandBuffer,
    input: &[EntityVertex],
    material: u32,
) -> Result<Option<EntityGpu>> {
    let mut positions = Vec::with_capacity(input.len());
    let mut indices = Vec::new();
    let mut uvs = Vec::with_capacity(input.len());
    let mut records = Vec::new();
    for quad in input.chunks_exact(4) {
        let base = u32::try_from(positions.len())?;
        let [r, g, b, a] = quad[0].rgba.to_le_bytes();
        let [r, g, b] = [r, g, b].map(|lane| srgb_to_linear(f32::from(lane) / 255.0));
        let tint = [r, g, b, 0.0]; // bindless entity atlas slot 0
        let alpha = (f32::from(a) / 255.0).to_bits();
        positions.extend(quad.iter().map(|v| v.position));
        uvs.extend(quad.iter().map(|v| v.uv));
        for order in [[0, 1, 2], [0, 2, 3]] {
            let [a, b, c] = order.map(|corner| quad[corner].position);
            let [x, y, z] = std::array::from_fn(|axis| b[axis] - a[axis]);
            let [u, v, w] = std::array::from_fn(|axis| c[axis] - a[axis]);
            let normal = [y * w - z * v, z * u - x * w, x * v - y * u];
            let len = normal.into_iter().map(|n| n * n).sum::<f32>().sqrt();
            if len <= 0.0 || !len.is_finite() {
                continue;
            }
            indices.extend(order.map(|corner| base + corner as u32));
            records.push(TerrainPrim {
                normal: [normal[0] / len, normal[1] / len, normal[2] / len, 0.0],
                tint,
                material_id: material,
                aux0: alpha,
                ..Default::default()
            });
        }
    }
    if records.is_empty() {
        return Ok(None);
    }
    let build = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
    let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let (pos, idx, uv, prim) = unsafe {
        (
            upload(device, memory, bytes(&positions), build)?,
            upload(device, memory, bytes(&indices), build | storage)?,
            upload(device, memory, bytes(&uvs), storage)?,
            upload(device, memory, bytes(&records), storage)?,
        )
    };
    let count = u32::try_from(records.len())?;
    let (blas, scratch) = unsafe {
        builder.entities(
            command,
            pos.address,
            idx.address,
            u32::try_from(positions.len())?,
            count,
        )
    }?;
    let geometry = EntityGeom {
        prim_addr: prim.address,
        idx_addr: idx.address,
        uv_addr: uv.address,
        ..Default::default()
    };
    Ok(Some(EntityGpu {
        blas,
        geometry,
        _inputs: vec![scratch, pos, idx, uv, prim],
    }))
}
