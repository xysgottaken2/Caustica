// SPDX-License-Identifier: LGPL-3.0-or-later

use crate::{
    abi::{
        BUCKET_CUTOUT, BUCKET_SOLID, BUCKET_TRANSLUCENT, BUCKET_WATER, TERRAIN_BUCKETS, TerrainPrim,
    },
    scene::{Mesh, RawVertex},
};

pub const OPAQUE_LAYER: u16 = 1 << 15;
pub const MATERIAL_OPAQUE: u32 = 0;
pub const MATERIAL_WATER: u32 = 1;
pub const MATERIAL_DIELECTRIC: u32 = 3;
const CUTOUT: u32 = 16;
const TRANSLUCENT: u32 = 32;
const HORIZON_LOD: u32 = 128;
const RAIN_EXPOSED: u32 = 8;
const RAIN_BIOME: u32 = 64;

#[derive(Clone, Copy)]
pub struct Surface {
    pub model: u32,
    pub rect: [f32; 4],
    pub emission: f32,
    pub biome_tint: bool,
}

#[derive(Default)]
pub struct PackedTerrain {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub uvs: Vec<[f32; 2]>,
    pub primitives: Vec<TerrainPrim>,
    pub counts: [u32; TERRAIN_BUCKETS],
    pub bases: [u32; TERRAIN_BUCKETS],
}

impl PackedTerrain {
    pub fn new(mesh: &Mesh, surfaces: &[Surface], far: bool) -> Option<Self> {
        let mut buckets: [Vec<(&[RawVertex], usize)>; TERRAIN_BUCKETS] = Default::default();
        for (translucent, vertices) in [(false, &mesh.solid), (true, &mesh.translucent)] {
            for quad in vertices.chunks_exact(4) {
                let layer = usize::from(quad[0].layer & !OPAQUE_LAYER);
                let model = surfaces.get(layer)?.model;
                let bucket = if model == MATERIAL_WATER {
                    BUCKET_WATER
                } else if translucent || model == MATERIAL_DIELECTRIC {
                    BUCKET_TRANSLUCENT
                } else if quad[0].layer & OPAQUE_LAYER == 0 {
                    BUCKET_CUTOUT
                } else {
                    BUCKET_SOLID
                };
                buckets[bucket].push((quad, layer));
            }
        }
        let mut output = Self::default();
        for (bucket, quads) in buckets.into_iter().enumerate() {
            output.bases[bucket] = u32::try_from(output.primitives.len()).ok()?;
            for (quad, layer) in quads {
                let material = surfaces[layer];
                let start = u32::try_from(output.positions.len()).ok()?;
                let tint = if material.biome_tint {
                    rgba_linear(quad[0].rgba)
                } else {
                    [1.0; 3]
                };
                let flags = match bucket {
                    BUCKET_CUTOUT => CUTOUT,
                    BUCKET_TRANSLUCENT => TRANSLUCENT,
                    _ => 0,
                } | if far { HORIZON_LOD } else { 0 }
                    | if (quad[0].light & 0xff) >= 240 {
                        RAIN_BIOME | RAIN_EXPOSED
                    } else {
                        0
                    };
                output
                    .positions
                    .extend(quad.iter().map(|vertex| vertex.position));
                for corners in [[0, 1, 2], [0, 2, 3]] {
                    let [a, b, c] = corners.map(|i| quad[i].position);
                    let Some(normal) = normal(a, b, c) else {
                        continue;
                    };
                    let [u, v, width, height] = material.rect;
                    output.indices.extend(corners.map(|i| start + i as u32));
                    output.uvs.extend(corners.map(|i| {
                        let [x, y] = mesh.uv(&quad[i]);
                        [u + x * width, v + y * height]
                    }));
                    output.primitives.push(TerrainPrim {
                        normal: [
                            normal[0],
                            normal[1],
                            normal[2],
                            material.emission + if bucket == BUCKET_CUTOUT { 2.0 } else { 0.0 },
                        ],
                        tint: [tint[0], tint[1], tint[2], 0.0],
                        material_id: layer as u32,
                        flags,
                        aux0: 0,
                        aux1: 0,
                    });
                    output.counts[bucket] += 1;
                }
            }
        }
        (!output.indices.is_empty()).then_some(output)
    }
}

fn normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<[f32; 3]> {
    let [x, y, z] = std::array::from_fn(|i| b[i] - a[i]);
    let [u, v, w] = std::array::from_fn(|i| c[i] - a[i]);
    let n = [y * w - z * v, z * u - x * w, x * v - y * u];
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    (length > 0.0 && length.is_finite()).then(|| n.map(|lane| lane / length))
}

pub fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn rgba_linear(rgba: u32) -> [f32; 3] {
    let [r, g, b, _] = rgba.to_le_bytes();
    [r, g, b].map(|c| srgb_to_linear(f32::from(c) / 255.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_mesh_keeps_repeat_count_and_bucket_offsets() {
        let quad = |layer| {
            (0..4).map(move |i| RawVertex {
                position: [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]][i],
                uv_fixed: [[0, 0], [128, 0], [128, 128], [0, 128]][i],
                layer,
                light: 0,
                rgba: u32::MAX,
            })
        };
        let mesh = Mesh {
            origin: [0; 3],
            uv_steps: 32.,
            solid: quad(0).chain(quad(OPAQUE_LAYER)).collect(),
            translucent: quad(1).collect(),
        };
        let solid = Surface {
            model: MATERIAL_OPAQUE,
            rect: [0.125, 0.25, 0.0625, 0.125],
            emission: 0.,
            biome_tint: false,
        };
        let scene = PackedTerrain::new(
            &mesh,
            &[
                solid,
                Surface {
                    model: MATERIAL_WATER,
                    ..solid
                },
            ],
            true,
        )
        .unwrap();
        assert_eq!(scene.counts, [2, 2, 0, 2]);
        assert_eq!(scene.bases, [0, 2, 4, 4]);
        assert_eq!(scene.uvs[2], [0.375, 0.75]);
        assert_eq!(scene.primitives[0].normal[..3], [0.0, 0.0, 1.0]);
        assert!(scene.primitives.iter().all(|p| p.flags & HORIZON_LOD != 0));
    }
}
