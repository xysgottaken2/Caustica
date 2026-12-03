fn lod_upload(renderer: &Renderer, key: TileKey, mesh: &SectionMesh, _value: ()) {
    crate::gfx::caustica_scene::far(renderer, key, mesh);
}
