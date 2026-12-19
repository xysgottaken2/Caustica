// Exposure adaptation: the single texel of kept lum_state carries the
// adapted EV in x (and the unclamped target in y). Auto exposure rises and
// falls at the configured rates toward the key value; manual mode pins it.

fn post(input: PostInput) -> vec4<f32> {
    // Average the meter's sixteen stripe cells (log domain).
    var sum = 0.0;
    for (var i = 0; i < 16; i = i + 1) {
        sum = sum + textureLoad(lum_raw, vec2<i32>(i, 0), 0).x;
    }
    let avg_log = sum / 16.0;
    let avg_lum = exp2(avg_log);

    var target = manual_ev;
    if exposure_mode == 0u {
        target = ev_from_lum(avg_lum);
    }

    // Previous state: x = adapted EV, y = whether it is meaningful yet.
    let prev = textureLoad(lum_state_previous, vec2<i32>(0, 0), 0);
    var ev = target;
    let dt = clamp(frame.delta_time, 0.0, 0.1);
    if prev.y > 0.5 {
        // Rise (brighter scene) at adapt_up, fall at adapt_down, per second.
        let rate = select(adapt_down, adapt_up, target > prev.x);
        let k = 1.0 - exp(-rate * dt * 8.0);
        ev = mix(prev.x, target, clamp(k, 0.0, 1.0));
    }
    ev = clamp(ev, min_ev, max_ev);
    return vec4<f32>(ev, target, 0.0, 1.0);
}
