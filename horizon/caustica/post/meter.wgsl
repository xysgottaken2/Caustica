// Auto-exposure metering: sixteen screen stripes of the chain, each reduced to
// one log-luminance cell of the kept lum_raw texture (rgba16float, 16x1).
// The adapt pass turns these into the exposure the grade applies.

fn post(input: PostInput) -> vec4<f32> {
    let stripe = clamp(i32(input.pixel.x), 0, 15);
    // Stratified taps across this stripe over the full frame height.
    var sum = 0.0;
    let taps = 48;
    for (var k = 0; k < taps; k = k + 1) {
        let u = (f32(stripe) + fract(f32(k) * 0.618 + 0.5)) / 16.0;
        let v = (f32(k) + 0.5) / f32(taps);
        let c = textureSample(input.color, linear_sampler, vec2<f32>(u, v)).rgb;
        let l = max(luminance(max(c, vec3<f32>(0.0))), 1e-5);
        sum = sum + log2(l);
    }
    let avg_log = sum / f32(taps);
    // The pass's return lands in lum_raw (its output), one texel per stripe.
    return vec4<f32>(avg_log, 0.0, 0.0, 1.0);
}
