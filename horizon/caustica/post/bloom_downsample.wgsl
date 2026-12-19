// Bloom downsample: 13-tap box-ish downsample from bloom_a (half res) into
// bloom_b (quarter res), quality-gated tap pattern.

fn post(input: PostInput) -> vec4<f32> {
    if !bloom {
        return vec4<f32>(0.0);
    }
    let texel = 1.0 / frame.resolution * 2.0; // bloom_a is half resolution
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    let offs = array<vec2<f32>, 9>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-2.0, 0.0), vec2<f32>(2.0, 0.0),
        vec2<f32>(0.0, -2.0), vec2<f32>(0.0, 2.0),
    );
    let taps: i32 = select(5, 9, bloom_quality >= 1u);
    for (var i = 0; i < 9; i = i + 1) {
        if i >= taps {
            break;
        }
        let c = textureSample(bloom_a, linear_sampler, input.uv + offs[i] * texel).rgb;
        let w = 1.0 / (1.0 + luminance(max(c, vec3<f32>(0.0))));
        sum = sum + c * w;
        wsum = wsum + w;
    }
    return vec4<f32>(sum / max(wsum, 1e-4), 1.0);
}
