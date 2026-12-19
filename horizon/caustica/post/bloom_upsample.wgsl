// Bloom upsample: tent blur from bloom_b (quarter res) back to bloom_c
// (half res), the radius scaled by Caustica's bloom-radius option.

fn post(input: PostInput) -> vec4<f32> {
    if !bloom {
        return vec4<f32>(0.0);
    }
    let texel = 1.0 / frame.resolution * 2.0;
    let r = (0.4 + 1.6 * bloom_radius) * texel;
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    // 3x3 tent with quality-dependent spread.
    let spread = select(0.75, 1.15, bloom_quality >= 3u);
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let o = vec2<f32>(f32(i), f32(j)) * r * spread;
            let w = (1.0 - abs(f32(i)) * 0.5) * (1.0 - abs(f32(j)) * 0.5);
            sum = sum + textureSample(bloom_b, linear_sampler, input.uv + o).rgb * w;
            wsum = wsum + w;
        }
    }
    // Low quality: a cheaper 4-tap cross instead (approximated by the tent).
    var c = sum / max(wsum, 1e-4);
    if bloom_quality == 0u {
        let c2 = textureSample(bloom_b, linear_sampler, input.uv + vec2<f32>(2.0, 0.0) * r).rgb;
        let c3 = textureSample(bloom_b, linear_sampler, input.uv + vec2<f32>(0.0, 2.0) * r).rgb;
        c = (c + c2 + c3) * 0.3333;
    }
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
