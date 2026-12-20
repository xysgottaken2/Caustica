// Caustica fog: ray-marched volumetric fog with Henyey-Greenstein forward
// scattering (god rays toward the sun), height falloff and the vanilla fog
// colour's biome tint. Runs unconditionally: with the fog option off it only
// applies the underwater haze (Caustica's underwater-haze) while the camera
// is submerged, and otherwise passes the picture through.

fn post(input: PostInput) -> vec4<f32> {
    let scene = input.color;
    let want_fog = fog;
    let want_haze = underwater_haze && frame.in_water > 0.05;
    if !want_fog && !want_haze {
        return scene;
    }

    let depth = input.depth;
    var dist = fog_distance;
    if depth > 0.0005 {
        // Distance to the hit: from reversed depth via two view positions.
        let p = view_position(input.uv, depth);
        dist = length(p);
        if dist > fog_distance && !want_haze {
            // Beyond the fog reach: only a rim of aerial perspective.
            let rim = 1.0 - exp(-max(0.0, dist - fog_distance) * 0.002);
            let far_fog = mix(scene.rgb, fog_tint(), rim * 0.35 * fog_biome_tint);
            return vec4<f32>(far_fog, scene.a);
        }
    }
    let march = min(dist, fog_distance * 2.0);
    if march <= 0.01 {
        return scene;
    }

    let dir = normalize(view_position(input.uv, max(depth, 1e-4)));
    let sun = normalize(frame.light_direction);
    let steps = 20;
    let step_len = march / f32(steps);
    var trans = 1.0;
    var inscatter = vec3<f32>(0.0);

    let b0 = fog_density * select(1.0, 0.35 + underwater_haze_strength, want_haze);
    if b0 <= 0.0001 {
        return scene;
    }

    var seed = hash12(input.pixel);
    for (var i = 0; i < 20; i = i + 1) {
        if i >= steps {
            break;
        }
        let t = (f32(i) + seed) * step_len;
        let p_world = frame.camera_position + dir * t;
        var sigma = b0;
        if fog_height_falloff > 0.0 {
            sigma = sigma * exp(-max(0.0, p_world.y - frame.camera_position.y) * (fog_height_falloff / 100.0));
        }
        // God rays: sun visibility every fourth step.
        var sunlit = 0.35;
        if (i % 4) == 0 && frame.has_ray_tracing == 1u && frame.sun_direction.y > 0.02 {
            if !trace_any(dir * t, sun, min(40.0 + t, 200.0)) {
                sunlit = 1.0;
            } else {
                sunlit = 0.12;
            }
        }
        let phase = hg_phase(dot(dir, sun), fog_anisotropy);
        let in_sc = ambient_sky() * 0.6 + sun_color() * phase * 2.6 * sunlit;
        let a_step = 1.0 - exp(-sigma * step_len);
        inscatter = inscatter + trans * a_step * in_sc;
        trans = trans * (1.0 - a_step);
        if trans < 0.01 {
            break;
        }
    }

    // Blend toward the vanilla fog colour by the biome/dimension tint.
    let fog_col = mix(inscatter / max(1e-4, 1.0 - trans), fog_tint(), fog_biome_tint * 0.35);
    var out_rgb = scene.rgb * trans + fog_col * (1.0 - trans);

    // Underwater haze: blue tint over everything at close range.
    if want_haze {
        let haze = clamp(0.25 * underwater_haze_strength + frame.in_water * 0.15, 0.0, 0.85);
        let tint = mix(vec3<f32>(0.04, 0.16, 0.28), vec3<f32>(0.1, 0.3, 0.45), underwater_blue_tint);
        out_rgb = mix(out_rgb, out_rgb + tint, haze);
    }
    return vec4<f32>(max(out_rgb, vec3<f32>(0.0)), scene.a);
}

fn fog_tint() -> vec3<f32> {
    return frame.fog_color;
}
