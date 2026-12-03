// SPDX-License-Identifier: LGPL-3.0-or-later
//! Reader for the pinned Horizon 26.3 render-capture ABI, not Minecraft game files.
use bytemuck::{Pod, Zeroable};
use serde::Deserialize;
use std::{fs::File, io::{BufReader, Read}, path::Path};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub tint: u32,
}
#[derive(Deserialize)]
pub struct Camera {
    pub camera: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov_degrees: f32,
}
#[derive(Deserialize)]
struct Renderer { min_y: i32 }
#[derive(Deserialize)]
struct Scene { renderer: Renderer, frame: Camera }
#[derive(Deserialize)]
struct Section { key: [i32; 3], solid: usize, translucent: usize }
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STRIDE: usize = 24;
const MAX_VERTICES: usize = 6_000_000;

fn vertex(bytes: &[u8], origin: [f64; 3]) -> Vertex {
    let mut position = [0.; 3];
    for i in 0..3 {
        let v = f32::from_le_bytes(bytes[4*i..4*i+4].try_into().unwrap());
        position[i] = (origin[i] + f64::from(v)) as f32;
    }
    Vertex { position, tint: u32::from_le_bytes(bytes[20..24].try_into().unwrap()) }
}

fn append_quad(out: &mut Vec<Vertex>, data: &[u8], origin: [f64; 3]) -> Result<()> {
    let q: Vec<_> = data.chunks_exact(STRIDE).map(|b| vertex(b, origin)).collect();
    if q.len() != 4 || q.iter().any(|v| v.position.iter().any(|x| !x.is_finite())) {
        return Err("invalid capture quad".into());
    }
    for index in [0, 1, 2, 0, 2, 3] { out.push(q[index]); }
    Ok(())
}

pub fn load(path: &Path) -> Result<(Camera, Vec<Vertex>)> {
    let scene: Scene = serde_json::from_reader(File::open(path.join("scene.json"))?)?;
    let sections: Vec<Section> = serde_json::from_reader(File::open(path.join("sections.json"))?)?;
    let camera = scene.frame;
    if camera.camera.iter().any(|v| !v.is_finite()) || !camera.yaw.is_finite()
        || !camera.pitch.is_finite() || !(1.0..179.0).contains(&camera.fov_degrees) {
        return Err("invalid capture camera".into());
    }
    let mut input = BufReader::new(File::open(path.join("sections.bin"))?);
    let mut vertices = Vec::new();
    let mut quad = [0u8; STRIDE*4];
    for section in sections {
        if section.solid % 4 != 0 || section.translucent % 4 != 0 {
            return Err("capture vertex count is not a quad multiple".into());
        }
        let origin = [
            f64::from(section.key[0])*16. - camera.camera[0],
            f64::from(section.key[1])*16. + f64::from(scene.renderer.min_y) - camera.camera[1],
            f64::from(section.key[2])*16. - camera.camera[2],
        ];
        let near = origin.iter().all(|x| x.abs() <= 112.);
        for _ in 0..section.solid/4 {
            input.read_exact(&mut quad)?;
            if near {
                if vertices.len() + 6 > MAX_VERTICES { return Err("near terrain exceeds prototype vertex budget; capture at a lower distance".into()); }
                append_quad(&mut vertices, &quad, origin)?;
            }
        }
        for _ in 0..section.translucent/4 { input.read_exact(&mut quad)?; }
    }
    if input.read(&mut [0u8; 1])? != 0 { return Err("unexpected trailing capture data".into()); }
    if vertices.is_empty() { return Err("capture has no nearby solid terrain".into()); }
    Ok((camera, vertices))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rebase_and_quad_indices() {
        let mut raw = [0u8; STRIDE*4];
        for i in 0..4 {
            raw[i*STRIDE..i*STRIDE+4].copy_from_slice(&(i as f32).to_le_bytes());
            raw[i*STRIDE+20..i*STRIDE+24].copy_from_slice(&0xff0080ffu32.to_le_bytes());
        }
        let mut out = Vec::new();
        append_quad(&mut out, &raw, [10., -2., 4.]).unwrap();
        assert_eq!(out.iter().map(|v| v.position[0]).collect::<Vec<_>>(), [10.,11.,12.,10.,12.,13.]);
        assert_eq!(out[0].position, [10., -2., 4.]);
        assert_eq!(out[0].tint, 0xff0080ff);
        assert_eq!(std::mem::size_of::<Vertex>(), 16);
    }
    #[test]
    fn rejects_nan() {
        let mut raw = [0u8; STRIDE*4];
        raw[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(append_quad(&mut Vec::new(), &raw, [0.;3]).is_err());
    }
}
