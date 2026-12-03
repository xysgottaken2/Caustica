fn device(mut value: wgpu::DeviceDescriptor<'_>) -> wgpu::DeviceDescriptor<'_> {
    if value.required_features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
        // wgpu requires explicit opt-in for experimental ray queries.
        value.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
    }
    value
}
