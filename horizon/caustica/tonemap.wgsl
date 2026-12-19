// Caustica tone map: auto/manual exposure already applied by the grade; here
// the operator curve (AgX, PBR Neutral, ACES, filmic, linear, psychovisual —
// the same list and order as the original's tonemap.operator), then gamma,
// saturation and contrast. Returns linear light 0..headroom as the reference
// requires.

fn tonemap(input: TonemapInput) -> vec3<f32> {
    var c = max(input.color, vec3<f32>(0.0));

    // Per-operator curve on the exposure-referred HDR value.
    switch tonemap_operator {
        case 0u: { // AgX (Blender-style fit)
            c = agx_tonemap(c);
        }
        case 1u: { // PBR Neutral (Hable)
            c = pbr_neutral(c);
        }
        case 2u: { // ACES (Narkowicz fit)
            c = aces_filmic(c);
        }
        case 3u: { // Filmic (Hable/Uncharted2-ish)
            c = filmic_hable(c);
        }
        case 4u: { // Linear passthrough (clamped later by headroom)
            c = min(c, vec3<f32>(frame.headroom));
        }
        case 5u: { // Psychovisual: luminance-preserving perceptual squeeze
            c = psychov(c);
        }
        default: {
            c = agx_tonemap(c);
        }
    }

    // Contrast around middle grey, saturation around luminance (display
    // referred now), then gamma.
    let l = luminance(c);
    c = max(vec3<f32>(0.0), (c - 0.18) * contrast + 0.18);
    c = mix(vec3<f32>(l), c, saturation);
    if abs(gamma - 1.0) > 1e-4 {
        c = pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / max(0.05, gamma)));
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(frame.headroom));
}

fn agx_tonemap(x: vec3<f32>) -> vec3<f32> {
    // AgX minimum contrast/saturation approximation (Troy Sobotka style,
    // as popularized by Blender): log2 encoding, sigmoidal contrast, rec709.
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    var v = max(x, vec3<f32>(0.0));
    v = log2(max(v, vec3<f32>(1e-10)));
    v = (v - min_ev) / (max_ev - min_ev);
    v = clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
    // Sigmoidal shoulder/toe (contrast 1.15, offset).
    v = pow(v, vec3<f32>(1.15));
    v = v * v * (3.0 - 2.0 * v); // smoothstep-ish S curve
    v = clamp(v * vec3<f32>(1.0, 0.97, 0.98), vec3<f32>(0.0), vec3<f32>(1.0));
    return srgbish(v);
}

fn srgbish(c: vec3<f32>) -> vec3<f32> {
    // The sigmoid output is roughly display-encoded already; convert toward
    // linear light so the engine's output encoding is neutral.
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2)) * 1.0;
}

fn pbr_neutral(x: vec3<f32>) -> vec3<f32> {
    // PBR Neutral tone mapper (Frozen Flash / Khronos-style).
    var c = max(x, vec3<f32>(0.0));
    let start_compression = 0.8 - 0.04;
    let desaturation = 0.15;
    let c_max = max(c.r, max(c.g, c.b));
    if c_max < 1e-5 {
        return vec3<f32>(0.0);
    }
    var ratio = c / c_max;
    // Desaturate extreme ratios (overbright highlights go white).
    let over = clamp((c_max - start_compression) / (1.0 - start_compression), 0.0, 1.0);
    ratio = mix(ratio, vec3<f32>(1.0), over * desaturation);
    c = ratio * min(c_max, 1.0 + (c_max - start_compression) * 0.0);
    // Compress toward white past the start point.
    let comp = start_compression + (1.0 - start_compression) * over;
    c = mix(ratio * c_max, vec3<f32>(comp), over * over);
    // Hmm: use a simple Reinhard-Jodie on top for the tail.
    let mapped = c * (1.0 + c / 64.0) / (1.0 + c);
    return clamp(mix(c, mapped, 0.5), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    // Narkowicz ACES fit.
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    let v = max(x, vec3<f32>(0.0));
    return clamp((v * (a * v + b)) / (v * (c * v + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn filmic_hable(x: vec3<f32>) -> vec3<f32> {
    // Uncharted2 filmic with the standard shoulder.
    let a = 0.15;
    let b = 0.50;
    let c = 0.10;
    let d = 0.20;
    let e = 0.02;
    let f = 0.30;
    let w = 11.2;
    let v = max(x, vec3<f32>(0.0));
    let num = (v * (a * v + c * b) + d * e) / (v * (a * v + b) + d * f) - e / f;
    let den = (w * (a * w + c * b) + d * e) / (w * (a * w + b) + d * f) - e / f;
    return clamp(num / den, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn psychov(x: vec3<f32>) -> vec3<f32> {
    // Psychovisual: compress luminance with a soft power curve, chroma aside.
    let l = luminance(max(x, vec3<f32>(0.0)));
    if l < 1e-5 {
        return vec3<f32>(0.0);
    }
    let lm = pow(l / (l + 0.6), 0.85) * 1.12;
    let ratio = x / l;
    return clamp(ratio * lm, vec3<f32>(0.0), vec3<f32>(1.0));
}
