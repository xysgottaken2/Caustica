fn upload(_value: (), renderer: &Renderer, key: SectionKey, mesh: &SectionMesh) {
    crate::gfx::caustica_scene::near(renderer, key, mesh);
}
