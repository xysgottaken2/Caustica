// Bloom prefilter: threshold-knee highlight extraction with Caustica's soft
// knee, written at half resolution (the bloom_a target).

fn post(input: PostInput) -> vec4<f32> {
    if !bloom {
        return vec4<f32>(0.0);
    }
    // Karis-style partial average over four taps to tame fireflies.
    var c0 = textureSample(previous, linear_sampler, input.uv + vec2<f32>(0.5, 0.5) / frame.resolution).rgb;
    var c1 = textureSample(previous, linear_sampler, input.uv + vec2<f32>(-0.5, 0.5) / frame.resolution).rgb;
    var c2 = textureSample(previous, linear_sampler, input.uv + vec2<f32>(0.5, -0.5) / frame.resolution).rgb;
    var c3 = textureSample(previous, linear_sampler, input.uv + vec2<f32>(-0.5, -0.5) / frame.resolution).rgb;
    if bloom_quality >= 2u {
        // High/Ultra: Karis anti-firefly weights.
        let w0 = 1.0 / (1.0 + luminance(c0));
        let w1 = 1.0 / (1.0 + luminance(c1));
        let w2 = 1.0 / (1.0 + luminance(c2));
        let w3 = 1.0 / (1.0 + luminance(c3));
        c0 = (c0 * w0 + c1 * w1 + c2 * w2 + c3 * w3) / max(1e-4, w0 + w1 + w2 + w3);
    } else {
        c0 = (c0 + c1 + c2 + c3) * 0.25;
    }

    // Soft-knee threshold (Unity/Jimenez style).
    let threshold = max(0.0, bloom_threshold);
    let knee = threshold * max(0.0, bloom_soft_knee) * 0.99;
    let br = max(c0.r, max(c0.g, c0.b));
    var contrib = max(br - (threshold - knee), 0.0);
    contrib = contrib * contrib;
    contrib = contrib / max(1e-4, 4.0 * knee + 1e-4);
    let over = max(br - threshold, 0.0);
    let w = clamp((contrib + over) / max(br, 1e-4), 0.0, 1.0);
    let bright = c0 * w;
    // Colour influence pulls toward white on low values.
    let grey = vec3<f32>(luminance(bright));
    let colored = mix(grey, bright, clamp(bloom_color_influence, 0.0, 1.0));
    return vec4<f32>(max(colored, vec3<f32>(0.0)), 1.0);
}
