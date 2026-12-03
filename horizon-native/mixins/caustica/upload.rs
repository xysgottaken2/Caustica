fn upload(renderer: &Renderer, key: SectionKey, mesh: &SectionMesh, _value: ()) {
    crate::gfx::caustica_scene::near(renderer, key, mesh);
}
