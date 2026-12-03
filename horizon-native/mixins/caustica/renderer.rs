// SPDX-License-Identifier: LGPL-3.0-or-later

use super::{Renderer, SectionKey};
use crate::{
    lod::TileKey,
    mesher::{SectionMesh, TILED_UV_STEPS, TerrainVertex, UV_STEPS},
};
use horizon_hdr::caustica::{Mesh, MeshKey, Meshes, RawVertex, far_origin, near_origin};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Default)]
struct SceneCapture {
    meshes: Meshes,
    stand_in: BTreeMap<TileKey, Arc<Mesh>>,
}

static SCENE: OnceLock<Mutex<SceneCapture>> = OnceLock::new();

fn scene() -> &'static Mutex<SceneCapture> {
    SCENE.get_or_init(|| Mutex::new(SceneCapture::default()))
}

fn enabled() -> bool {
    std::env::var_os("CAUSTICA_VULKAN").as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn copy(v: &TerrainVertex) -> RawVertex {
    RawVertex {
        position: v.pos,
        uv_fixed: v.uv,
        layer: v.layer,
        light: v.light,
        rgba: v.color,
    }
}

fn source(m: &SectionMesh, origin: [i64; 3], uv_steps: f32) -> Arc<Mesh> {
    Arc::new(Mesh {
        origin,
        uv_steps,
        solid: m.solid.iter().map(copy).collect(),
        translucent: m.translucent.iter().map(copy).collect(),
    })
}

pub(crate) fn near(renderer: &Renderer, key: SectionKey, mesh: &SectionMesh) {
    if !enabled() || !renderer.sections.contains(key) {
        return;
    }
    if let Ok(mut scene) = scene().lock() {
        let origin = near_origin(key.0, key.1, key.2, renderer.layout.min_y());
        scene.meshes.insert(
            MeshKey::Near(key.0, key.1, key.2),
            source(mesh, origin, UV_STEPS),
        );
    }
}

fn far_key(k: TileKey) -> MeshKey {
    MeshKey::Far {
        x: k.x,
        z: k.z,
        level: k.level,
    }
}

pub(crate) fn far(renderer: &Renderer, key: TileKey, mesh: &SectionMesh) {
    if !enabled() {
        return;
    }
    let Some(tile) = renderer.lods.get(&key) else {
        remove_far(key);
        return;
    };
    if let Some(origin) = far_origin(key.x, key.z, key.level)
        && let Ok(mut scene) = scene().lock()
    {
        let previous = scene
            .meshes
            .insert(far_key(key), source(mesh, origin, TILED_UV_STEPS));
        if let Some(previous) = previous
            && tile.caustica_uses_previous()
        {
            scene.stand_in.entry(key).or_insert(previous);
        } else if !tile.caustica_uses_previous() {
            scene.stand_in.remove(&key);
        }
    }
}

pub(crate) fn remove_near(key: SectionKey) {
    if enabled()
        && let Ok(mut scene) = scene().lock()
    {
        scene.meshes.remove(&MeshKey::Near(key.0, key.1, key.2));
    }
}

pub(crate) fn retain_near(renderer: &Renderer) {
    if enabled()
        && let Ok(mut scene) = scene().lock()
    {
        scene.meshes.retain(|key, _| match key {
            MeshKey::Near(x, y, z) => renderer.sections.contains((*x, *y, *z)),
            MeshKey::Far { .. } => true,
        });
    }
}

pub(crate) fn remove_far(key: TileKey) {
    if enabled()
        && let Ok(mut scene) = scene().lock()
    {
        scene.meshes.remove(&far_key(key));
        scene.stand_in.remove(&key);
    }
}

pub(crate) fn clear_far() {
    if enabled()
        && let Ok(mut scene) = scene().lock()
    {
        scene
            .meshes
            .retain(|key, _| matches!(key, MeshKey::Near(..)));
        scene.stand_in.clear();
    }
}

pub(crate) fn clear() {
    if enabled()
        && let Ok(mut scene) = scene().lock()
    {
        *scene = SceneCapture::default();
    }
}

pub(super) fn snapshot(renderer: &Renderer) -> Meshes {
    let Ok(mut scene) = scene().lock() else {
        return Meshes::new();
    };
    scene.stand_in.retain(|key, _| {
        renderer
            .lods
            .get(key)
            .is_some_and(|tile| tile.caustica_uses_previous())
    });
    scene
        .meshes
        .iter()
        .filter_map(|(&key, mesh)| {
            let chosen = match key {
                MeshKey::Near(..) => mesh,
                MeshKey::Far { x, z, level } => {
                    let tile_key = TileKey { x, z, level };
                    let tile = renderer.lods.get(&tile_key)?;
                    if !tile.caustica_visible() {
                        return None;
                    }
                    scene.stand_in.get(&tile_key).unwrap_or(mesh)
                }
            };
            Some((key, chosen.clone()))
        })
        .collect()
}
