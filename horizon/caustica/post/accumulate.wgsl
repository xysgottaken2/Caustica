// Temporal accumulation into the kept `hist` resource (the pass's output):
// rgb the accumulated radiance, a the linear view distance for the temporal
// rejection the next frame does. History is reprojected with
// previous_view_projection plus frame.previous_jitter, and rejected on
// disocclusion (stored depth vs the reprojected one) and on camera cuts
// (frame.view_epoch changes clear the resource to zeros).

fn post(input: PostInput) -> vec4<f32> {
    if !denoiser {
        return vec4<f32>(0.0);
    }
    let texel = vec2<i32>(input.pixel);
    let current = input.color.rgb;
    let depth = input.depth;

    // Rebuild this pixel's world point (jitter removed from the clip position).
    let ndc = vec2<f32>(input.uv.x * 2.0 - 1.0, 1.0 - input.uv.y * 2.0);
    let clip = vec4<f32>(ndc - frame.jitter, depth, 1.0);
    let view4 = frame.projection_inverse * clip;
    let view = view4.xyz / view4.w;
    let world = (frame.view_inverse * vec4<f32>(view, 0.0)).xyz;

    // Where it was last frame (camera-relative of last frame's camera).
    let world_prev = world + frame.camera_motion;
    var clip_p = frame.previous_view_projection * vec4<f32>(world_prev, 1.0);
    var uv_p = clip_p.xy / max(abs(clip_p.w), 1e-6) * sign(clip_p.w);
    uv_p = uv_p + frame.previous_jitter;
    let uv_prev = vec2<f32>(uv_p.x * 0.5 + 0.5, 0.5 - uv_p.y * 0.5);

    // A gap (pause, world load): start over.
    if frame.delta_time <= 0.0 || frame.reset_reasons != 0u {
        return vec4<f32>(current, linear_view_distance(depth));
    }

    if any(uv_prev < vec2<f32>(0.0)) || any(uv_prev > vec2<f32>(1.0)) {
        return vec4<f32>(current, linear_view_distance(depth));
    }

    let stored = textureSampleLevel(hist_previous, linear_sampler, uv_prev, 0.0);
    // a holds last frame's view distance at the reprojected point: compare
    // against this frame's distance to the surface now at this pixel.
    let mine = linear_view_distance(depth);
    if stored.a <= 0.0 || abs(stored.a - mine) > max(0.35, 0.08 * mine) {
        return vec4<f32>(current, mine);
    }

    // Blend: quick convergence on change, slow tail afterwards.
    let alpha = clamp(0.35 + 6.0 * frame.delta_time, 0.05, 1.0);
    let outc = mix(stored.rgb, current, alpha);
    return vec4<f32>(outc, mine);
}

// View distance from reversed depth, roughly linear in the near field.
fn linear_view_distance(depth: f32) -> f32 {
    // Reversed depth: 1 near, 0 far. Use 1/depth hyperbolic mapping.
    let d = max(depth, 1e-5);
    return 1.0 / d;
}
