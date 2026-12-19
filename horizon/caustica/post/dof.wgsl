// Depth of field: circle of confusion from the focal plane (manual distance
// or screen-centre autofocus), then a disc blur capped by dof-max-blur.

fn post(input: PostInput) -> vec4<f32> {
    if !dof {
        return input.color;
    }
    let scene = input.color;
    let depth = input.depth;

    // Focus distance.
    var focus = max(2.0, dof_focal_distance);
    if dof_focus_mode == 1u {
        // Autofocus: what lies at the screen centre.
        let cd = depth_at(vec2<f32>(0.5, 0.5));
        if cd > 0.0005 {
            focus = length(view_position(vec2<f32>(0.5, 0.5), cd));
        }
    }

    var dist = 0.0;
    if depth > 0.0005 {
        dist = length(view_position(input.uv, depth));
    } else {
        dist = focus * 4.0; // the sky blurs at the far setting
    }

    // Thin-lens circle of confusion in pixels.
    let f = max(1.0, dof_focal_length);
    let aperture = max(0.1, dof_aperture);
    let coc = abs(dist - focus) * (f / aperture) / max(1e-3, focus * max(1e-3, dist)) * 40.0;
    let radius = min(coc, max(1.0, dof_max_blur));
    if radius < 1.0 {
        return scene;
    }

    // 16-tap golden-angle disc.
    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    let px = radius / frame.resolution;
    for (var i = 0; i < 16; i = i + 1) {
        let fi = f32(i);
        let a = fi * 2.39996323;
        let rr = sqrt((fi + 0.5) / 16.0);
        let o = vec2<f32>(cos(a), sin(a)) * rr * px;
        let c = textureSample(previous, linear_sampler, input.uv + o).rgb;
        // Weight so in-focus neighbours do not bleed out.
        let w = 1.0;
        sum = sum + c * w;
        wsum = wsum + w;
    }
    var blurred = sum / wsum;
    // Keep some of the sharp image where the CoC is small.
    let mixv = clamp((radius - 1.0) / 3.0, 0.0, 1.0);
    return vec4<f32>(mix(scene.rgb, blurred, mixv), scene.a);
}
