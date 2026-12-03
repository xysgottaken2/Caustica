fn lod_upload(_value: (), renderer: &Renderer, key: TileKey, mesh: &SectionMesh) {
    crate::gfx::caustica_scene::far(renderer, key, mesh);
}
