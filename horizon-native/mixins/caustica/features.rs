fn features(value: wgpu::Features, adapter: &wgpu::Adapter) -> wgpu::Features {
    if crate::gfx::caustica_rt::enabled() { value | (adapter.features() & wgpu::Features::EXPERIMENTAL_RAY_QUERY) } else { value }
}
