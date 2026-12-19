// SVGF-style single a-trous step over the accumulated history, guided by the
// material stage's normals and albedo (depth from the accumulated alpha).
// Writes the denoised picture back into the chain.

fn post(input: PostInput) -> vec4<f32> {
    let texel = vec2<i32>(input.pixel);
    let center = textureLoad(hist, texel, 0);
    let c_depth = center.a;
    let c_lum = luminance(max(center.rgb, vec3<f32>(0.0)));

    let surf_c = surface_at(texel);
    let alb_c = albedo_at(texel);

    // Spatial width: noisier where the current pixel is brighter (more
    // variance in fresh path tracing).
    let sigma_l = max(0.02, c_lum * 0.35);
    let sigma_alb = 0.12;
    let sigma_d = max(0.02, c_depth * 0.02);

    // Three-by-three a-trous.
    var sum_w = 0.0;
    var sum = vec3<f32>(0.0);
    let kernel = array<f32, 9>(0.0625, 0.125, 0.0625, 0.125, 0.25, 0.125, 0.0625, 0.125, 0.0625);
    var k = 0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let t = texel + vec2<i32>(i, j);
            let s = textureLoad(hist, t, 0);
            let surf = surface_at(t);
            let alb = albedo_at(t);
            let d_s = s.a;

            // Weights: geometric, normal, albedo, luminance, depth.
            let w_g = kernel[k];
            k = k + 1;
            var w_n = 1.0;
            if surf_c.present && surf.present {
                w_n = pow(max(0.0, dot(surf_c.normal, surf.normal)), 64.0);
            } else if surf_c.present != surf.present {
                w_n = 0.0;
            }
            var w_a = 1.0;
            if alb_c.present && alb.present {
                let da = alb_c.albedo - alb.albedo;
                w_a = exp(-dot(da, da) / max(1e-4, sigma_alb * sigma_alb));
            }
            let l_s = luminance(max(s.rgb, vec3<f32>(0.0)));
            let w_l = exp(-abs(l_s - c_lum) / max(1e-4, sigma_l));
            let w_d = exp(-abs(d_s - c_depth) / max(1e-4, sigma_d));

            let w = w_g * w_n * w_a * w_l * w_d;
            sum_w = sum_w + w;
            sum = sum + s.rgb * w;
        }
    }
    var outc = center.rgb;
    if sum_w > 1e-5 {
        outc = sum / sum_w;
    }
    return vec4<f32>(max(outc, vec3<f32>(0.0)), 1.0);
}
