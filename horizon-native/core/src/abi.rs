// SPDX-License-Identifier: LGPL-3.0-or-later
//! CPU representation of the original Caustica shader ABI. No WGSL substitute.
//! These fixed layouts match world_common.slang and the Java serializers.
pub use crate::layouts::{BreakEntry, MaterialHeader, PackedRestirReservoir, WorldPush, WorldPushConstants};
#[repr(C,align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerrainPrim {
    pub normal:[f32;4], pub tint:[f32;4],
    pub material_id:u32, pub flags:u32, pub aux0:u32, pub aux1:u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Section {pub prim_addr:u64, pub uv_addr:u64, pub tri_base:[u32;4]}
#[repr(C,align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityGeom {
    pub prim_addr:u64,pub idx_addr:u64,pub uv_addr:u64,pub disp_addr:u64,
    pub rigid_disp:[f32;4],pub tri_base:[u32;2],pub flags:u32,pub reserved:u32,
}
#[repr(C,align(16))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub pos:[f32;3],pub le:u32,pub half_uxy:u32,pub half_uz_vx:u32,pub half_vyz:u32,pub section:u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightAlias{pub alias_index:u32,pub accept:f32}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightGridCell{pub span_offset:u32,pub span_count:u32,pub inv_weight_sum:f32}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightGridSpan{pub first_light:u32,pub alias_first_light:u32,pub packed_light_counts:u32,pub accept:f32}
pub const BUCKET_SOLID:usize=0;
pub const BUCKET_CUTOUT:usize=1;
pub const BUCKET_TRANSLUCENT:usize=2;
pub const BUCKET_WATER:usize=3;
pub const TERRAIN_BUCKETS:usize=4;
pub const SBT_TERRAIN_RADIANCE_OFFSET:u32=0;
pub const SBT_TERRAIN_SHADOW_OFFSET:u32=4;
pub const SBT_ENTITY_OFFSET:u32=8;
pub const SBT_HIT_GROUP_COUNT:u32=16;
const _:()={
    use core::mem::{size_of,offset_of};
    assert!(size_of::<WorldPushConstants>()==128);
    assert!(offset_of!(WorldPushConstants,dh_table_addr)==24);
    assert!(offset_of!(WorldPushConstants,frame_index)==112);
    assert!(size_of::<TerrainPrim>()==48);
    assert!(offset_of!(TerrainPrim,material_id)==32);
    assert!(size_of::<MaterialHeader>()==80);
    assert!(offset_of!(MaterialHeader,params)==48);
    assert!(size_of::<Section>()==32);
    assert!(offset_of!(Section,tri_base)==16);
    assert!(size_of::<EntityGeom>()==64);
    assert!(offset_of!(EntityGeom,flags)==56);
    assert!(size_of::<Light>()==32);
    assert!(offset_of!(Light,le)==12);
    assert!(size_of::<LightAlias>()==8);
    assert!(size_of::<LightGridCell>()==12);
    assert!(size_of::<LightGridSpan>()==16);
};
/// SBT stride and total byte count, matching the original base-aligned SBT.
pub fn sbt_layout(handle_size:u32,handle_alignment:u32,base_alignment:u32,max_stride:u32,raygens:u32,misses:u32)->Option<(u32,u64)>{
    if handle_size==0 || !handle_alignment.is_power_of_two() || !base_alignment.is_power_of_two() || raygens==0 || misses==0{return None;}
    let align=handle_alignment.max(base_alignment);
    let stride=handle_size.checked_add(align-1)? & !(align-1);
    if stride>max_stride{return None;}
    let groups=raygens.checked_add(misses)?.checked_add(SBT_HIT_GROUP_COUNT)?;
    Some((stride,u64::from(stride)*u64::from(groups)))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn layout(){assert_eq!(sbt_layout(32,32,64,4096,2,3),Some((64,1344)));assert_eq!(sbt_layout(32,32,64,32,2,3),None);}
}
