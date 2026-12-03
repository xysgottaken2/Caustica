// SPDX-License-Identifier: LGPL-3.0-or-later
// Native bridge, not the original Vulkan renderer yet. No visual override.
use crate::{lod::TileKey,mesher::{SectionMesh,TerrainVertex,UV_STEPS,TILED_UV_STEPS}};
use super::SectionKey;
use std::sync::{Mutex,OnceLock};
// SPDX-License-Identifier: LGPL-3.0-or-later
use std::collections::BTreeMap;
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub enum MeshKey{Near(i32,i32,i32),Far{ x:i32,z:i32,level:u8 }}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct RawVertex{
    pub position:[f32;3],pub uv_fixed:[u16;2],pub layer:u16,pub light:u16,pub rgba:u32,
}
#[derive(Clone,Debug)]
pub struct Mesh {
    pub origin:[i64;3], pub uv_steps:f32, pub solid:Vec<RawVertex>,pub translucent:Vec<RawVertex>,
}
impl Mesh {
    pub fn valid(&self)->bool{
        self.uv_steps.is_finite()&&self.uv_steps>0.&&[&self.solid,&self.translucent].iter().all(|v|v.len()%4==0&&v.iter().all(|v|v.position.iter().all(|x|x.is_finite())))
    }
    pub fn rebased(&self,v:&RawVertex,anchor:[i64;3])->[f32;3]{
        core::array::from_fn(|i|((self.origin[i] as i128-anchor[i] as i128) as f64+f64::from(v.position[i])) as f32)
    }
    pub fn uv(&self,v:&RawVertex)->[f32;2]{v.uv_fixed.map(|u|f32::from(u)/self.uv_steps)}
}
pub fn near_origin(x:i32,y:i32,z:i32,min_y:i32)->[i64;3]{
    [i64::from(x)*16,i64::from(y)*16+i64::from(min_y),i64::from(z)*16]
}
pub fn far_origin(x:i32,z:i32,level:u8)->Option<[i64;3]>{
    let size=16i64.checked_shl(u32::from(level))?;
    if size<=0{return None;}
    Some([i64::from(x).checked_mul(size)?,0,i64::from(z).checked_mul(size)?])
}
#[derive(Default)]
pub struct Scene {pub meshes:BTreeMap<MeshKey,Mesh>,pub revision:u64}
impl Scene{
    pub fn upsert(&mut self,key:MeshKey,m:Mesh)->bool{
        if !m.valid(){return false;}
        if m.solid.is_empty()&&m.translucent.is_empty(){self.meshes.remove(&key);}else{self.meshes.insert(key,m);}
        self.revision=self.revision.wrapping_add(1);true
    }
    pub fn remove(&mut self,key:MeshKey){if self.meshes.remove(&key).is_some(){self.revision=self.revision.wrapping_add(1);}}
    pub fn clear_far(&mut self){self.meshes.retain(|k,_|!matches!(k,MeshKey::Far{..}));self.revision=self.revision.wrapping_add(1);}
    pub fn clear(&mut self){self.meshes.clear();self.revision=self.revision.wrapping_add(1);}
}
#[cfg(test)]
mod tests{
    use super::*;
    fn mesh(origin:[i64;3],uv_steps:f32)->Mesh{
        Mesh{origin,uv_steps,solid:vec![RawVertex{position:[1.,2.,3.],uv_fixed:[32,64],layer:32769,light:0xabcd,rgba:0xff123456};4],translucent:vec![]}
    }
    #[test]fn tile_coordinates_and_uv(){
        let o=far_origin(-2,3,5).unwrap();assert_eq!(o,[-1024,0,1536]);
        let m=mesh(o,32.);assert_eq!(m.uv(&m.solid[0]),[1.,2.]);assert_eq!(m.rebased(&m.solid[0],[-1024,-64,1536]),[1.,66.,3.]);assert_eq!(m.solid[0].layer,32769);
        assert_eq!(near_origin(-2,3,4,-64),[-32,-16,64]);
    }
    #[test]fn lifecycle(){
        let mut s=Scene::default();let n=MeshKey::Near(0,0,0);let f=MeshKey::Far{x:0,z:0,level:1};
        assert!(s.upsert(n,mesh([0;3],32768.)));assert!(s.upsert(f,mesh([0;3],32.)));s.clear_far();assert!(s.meshes.contains_key(&n));assert!(!s.meshes.contains_key(&f));
        s.remove(n);assert!(s.meshes.is_empty());
    }
}

static SCENE:OnceLock<Mutex<Scene>>=OnceLock::new();
fn scene()->&'static Mutex<Scene>{SCENE.get_or_init(||Mutex::new(Scene::default()))}
fn copy(v:&TerrainVertex)->RawVertex{
    RawVertex{position:v.pos,uv_fixed:v.uv,layer:v.layer,light:v.light,rgba:v.color}
}
fn source(m:&SectionMesh,origin:[i64;3],uv_steps:f32)->Mesh{
    Mesh{origin,uv_steps,solid:m.solid.iter().map(copy).collect(),translucent:m.translucent.iter().map(copy).collect()}
}
pub(crate) fn near(key:SectionKey,min_y:i32,m:&SectionMesh){
    if let Ok(mut s)=scene().lock(){s.upsert(MeshKey::Near(key.0,key.1,key.2),source(m,near_origin(key.0,key.1,key.2,min_y),UV_STEPS));}
}
fn far_key(k:TileKey)->MeshKey{MeshKey::Far{x:k.x,z:k.z,level:k.level}}
pub(crate) fn far(k:TileKey,m:&SectionMesh){
    if let Some(origin)=far_origin(k.x,k.z,k.level){if let Ok(mut s)=scene().lock(){s.upsert(far_key(k),source(m,origin,TILED_UV_STEPS));}}
}
pub(crate) fn remove_far(k:TileKey){if let Ok(mut s)=scene().lock(){s.remove(far_key(k));}}
pub(crate) fn clear_far(){if let Ok(mut s)=scene().lock(){s.clear_far();}}
pub(crate) fn clear(){if let Ok(mut s)=scene().lock(){s.clear();}}
