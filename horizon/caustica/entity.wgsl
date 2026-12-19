// Caustica entities: the traced-lighting look for mobs, block entities, items,
// particles and (optionally) the first-person hand. The vanilla formula from
// the reference is the base; Caustica's scene lighting rides on top.

fn entity(input: EntityInput) -> Surface {
    // Vanilla's order: albedo * tint * shade, the flash over it, then light.
    let base = input.albedo.rgb * input.tint.rgb * input.shade;
    let gamma = vec3<f32>(1.0 / 2.2);
    var lit = pow(mix(pow(max(base, vec3<f32>(0.0)), gamma), pow(input.overlay.rgb, gamma), input.overlay.a), vec3<f32>(2.2));

    // The hand keeps vanilla's lighting unless Trace-lit hand is on.
    let hand_ok = input.kind != 3u || hand_traced;
    if !hand_ok {
        return Surface(vec4<f32>(lit * input.lightmap, input.albedo.a * input.tint.a));
    }

    let n = input.normal;
    let world_pos = input.position + frame.camera_position;
    let sun = normalize(frame.light_direction);
    let v = normalize(-input.position);

    // Sun with the shadow map and cloud shadow, as terrain gets.
    var sun_vis = 0.0;
    if frame.has_shadow == 1u && dot(n, sun) > 0.0 {
        let sp = shadow_position(input.position + n * 0.03);
        sun_vis = textureSampleCompareLevel(shadow_map, shadow_sampler, sp.xy, sp.z);
    } else if dot(n, sun) > 0.0 {
        sun_vis = 1.0;
    }
    let cshadow = cloud_shadow(world_pos, frame.time);
    let sun_col = sun_color() * sun_vis * cshadow;
    let ndl = max(0.0, dot(n, sun));
    var direct = sun_col * ndl;

    // A soft specular for armour and wet-looking surfaces.
    direct = direct + sun_col * ggx(n, v, sun, 0.4) * ndl * 0.25;

    // Vanilla lightmap base with weather dimming.
    var ambient = input.lightmap;
    if weather_lighting {
        let dim = weather_dim();
        ambient = ambient * (1.0 - 0.3 * dim);
    }

    // Block lights and the pack's coloured lights at the entity.
    let blc = block_light_color(input.position);
    var block_light = blc.rgb * input.light.x;
    let dyn = dynamic_light_at(input.position);
    block_light = block_light + blc.rgb * dyn;
    let flash = lightning_light_at(n, input.position);

    // Full-light surfaces (glow layers): Caustica's entity glow keeps them
    // shining in the traced image while entities_glow is on.
    var emissive = vec3<f32>(0.0);
    if entities_glow && input.full_light {
        emissive = input.albedo.rgb * input.tint.rgb * 0.85;
    }

    // Ray-traced entities option: without it, the vanilla-shaped light only.
    if !entities {
        return Surface(vec4<f32>(lit * input.lightmap + emissive, input.albedo.a * input.tint.a));
    }

    // Caustica's scene lighting on the entity: sun (shadowed), weather-dimmed
    // ambient, block and coloured lights, the mod's flash, plus the glow layer.
    let shade_term = input.shade;
    lit = input.albedo.rgb * input.tint.rgb * shade_term *
        (direct + ambient + block_light + input.colored_light + flash) + emissive;
    // The hurt/TNT flash overlay rides over the lit surface.
    lit = mix(lit, input.overlay.rgb * (direct + ambient + block_light + flash) * 2.0 + emissive, input.overlay.a);

    set_surface(n, 0.35, 0.0);
    return Surface(vec4<f32>(max(lit, vec3<f32>(0.0)), input.albedo.a * input.tint.a));
}
