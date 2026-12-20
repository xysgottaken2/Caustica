// Caustica grade (last pass): applies the adapted exposure, adds the bloom
// pyramid's glow, the mod's lightning flash bloom, the raindrop-lens
// refraction over the picture, and Caustica's final pre-tonemap touches.

fn post(input: PostInput) -> vec4<f32> {
    var color = input.color.rgb;

    // --- raindrop lens (Caustica rain-refraction) over the picture ---
    if rain_refraction && frame.rain > 0.02 {
        let cell = floor(input.pixel / 14.0);
        let rnd = hash12(cell);
        let drop_on = step(1.0 - 0.4 * frame.rain, rnd);
        if drop_on > 0.5 {
            let local = fract(input.pixel / 14.0) - 0.5 - (vec2<f32>(hash12(cell + 7.0), hash12(cell + 13.0)) - 0.5) * 0.5;
            let d = length(local);
            // A ring lens: displace the sample outward from the droplet centre.
            let w = exp(-6.0 * d) * frame.rain;
            let offset = normalize(local + 1e-4) * w * 0.012 * rain_refraction_strength;
            let uv2 = clamp(input.uv + offset, vec2<f32>(0.0), vec2<f32>(1.0));
            color = textureSample(previous, linear_sampler, uv2).rgb;
        }
    }

    // --- exposure ---
    let state = textureLoad(lum_state, vec2<i32>(0, 0), 0);
    let ev = state.x + exposure_bias;
    color = color * exp2(ev);

    // --- bloom ---
    if bloom && bloom_intensity > 0.0 {
        // Sample the upsampled half-res glow with the radius in screen space.
        let r = (0.5 + 2.5 * bloom_radius) / frame.resolution;
        var glow = vec3<f32>(0.0);
        glow = glow + textureSample(bloom_c, linear_sampler, input.uv).rgb * 0.5;
        glow = glow + textureSample(bloom_c, linear_sampler, input.uv + vec2<f32>(r.x, 0.0)).rgb * 0.125;
        glow = glow + textureSample(bloom_c, linear_sampler, input.uv - vec2<f32>(r.x, 0.0)).rgb * 0.125;
        glow = glow + textureSample(bloom_c, linear_sampler, input.uv + vec2<f32>(0.0, r.y)).rgb * 0.125;
        glow = glow + textureSample(bloom_c, linear_sampler, input.uv - vec2<f32>(0.0, r.y)).rgb * 0.125;
        color = color + glow * bloom_intensity;
    }

    // --- the mod's lightning flash: a small screen bloom around the strike ---
    let pulse = lightning_pulse();
    if pulse > 0.0 {
        let strike = lightning_position();
        let clip = frame.projection * frame.view * vec4<f32>(strike, 1.0);
        if clip.w > 0.0 {
            let uv_s = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
            let d = length((input.uv - uv_s) * vec2<f32>(frame.resolution.x / frame.resolution.y, 1.0));
            let halo = exp(-d * 6.0) * pulse;
            color = color + vec3<f32>(0.7, 0.78, 1.0) * halo * 0.35;
        }
    }

    // Guard: keep HDR but finite before the tone map.
    color = clamp(color, vec3<f32>(0.0), vec3<f32>(65000.0));
    if any(color != color) {
        color = vec3<f32>(0.0);
    }
    return vec4<f32>(color, input.color.a);
}
