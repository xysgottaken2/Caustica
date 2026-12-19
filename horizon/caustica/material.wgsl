// Caustica terrain: LabPBR materials, parallax occlusion, wetness, foliage
// subsurface scattering, cloud-shadowed direct light, water waves with
// reflection and refraction, and set_surface feeding the post chain.

struct Pbr {
    normal: vec3<f32>,
    smoothness: f32,
    reflectance: f32,
    porosity: f32,
    emission: f32,
    albedo: vec4<f32>,
}

// Parallax occlusion mapping: march the height map along the view ray.
fn caustica_pom(uv_in: vec2<f32>, n: vec3<f32>, t: vec3<f32>, pos: vec3<f32>, displaced: f32) -> vec2<f32> {
    if !parallax || !block_pbr_maps() {
        return uv_in;
    }
    let cam_dist = length(pos);
    // [displacement] already put near geometry where the relief lies: a march
    // there would count the depth twice.
    if cam_dist > parallax_distance || displaced > 0.001 {
        return uv_in;
    }
    let view_dir = normalize(pos); // camera-relative: pos is the view ray
    // How steeply the ray crosses the surface (shallow angles march more).
    let facing = abs(dot(view_dir, n));
    let steps = clamp(floor(4.0 + 16.0 * parallax_quality * (1.0 - facing)), 2.0, 32.0);
    let depth = 0.1 * parallax_strength;
    // Project the view ray into uv space along the tangent frame.
    let bitangent = cross(n, t.xyz) * t.w;
    var ray_v = vec3<f32>(
        dot(view_dir, t.xyz),
        dot(view_dir, bitangent),
        dot(view_dir, n),
    );
    if abs(ray_v.z) < 1e-4 {
        return uv_in;
    }
    ray_v = normalize(ray_v);
    let delta = (ray_v.xy / max(0.05, abs(ray_v.z))) * depth / steps;
    var current = uv_in - delta; // start just outside the surface
    var layer = 0.0;
    var found = 0.0;
    var prev = current;
    for (var i = 0; i < 32; i = i + 1) {
        if f32(i) >= steps {
            break;
        }
        current = current + delta;
        layer = (f32(i) + 1.0) / steps;
        let h = block_normal_map_level(current, 0.0).a;
        // Height 1 is the top of the relief: the ray (depth `layer`, 0 at the
        // face) is under the surface once the map's height drops below it.
        if h < layer {
            prev = current - delta;
            found = 1.0;
            break;
        }
    }
    if found < 0.5 {
        return uv_in;
    }
    if parallax_smoothing {
        // Binary refine.
        var lo = prev;
        var hi = current;
        for (var i = 0; i < 6; i = i + 1) {
            let mid = (lo + hi) * 0.5;
            let h = block_normal_map_level(mid, 0.0).a;
            if h >= layer {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        current = hi;
    }
    return current;
}

fn material(input: MaterialInput) -> Surface {
    var uv = input.uv;
    var n = input.normal;
    let t = input.tangent;

    // ---- parallax occlusion ----
    if parallax && !input.translucent {
        uv = caustica_pom(input.uv, n, t, input.position, input.displaced);
    }

    var tex = block_texture(uv);
    // Keep the alpha test honest: fall back to the drawn texel at grazing
    // angles where the march leaves the sprite.
    if tex.a < 0.01 {
        tex = block_texture(input.uv);
        uv = input.uv;
    }
    var albedo = tex * input.tint;

    // ---- LabPBR ----
    var nrm = n;
    var smoothness = 0.1;
    var reflectance = 0.04;
    var porosity = 0.0;
    var tex_emission = 0.0;
    if block_pbr_maps() {
        let nmap = block_normal_map_level(uv, 0.0);
        let smap = block_specular_map_level(uv, 0.0);
        // Tangent-space normal to world axes.
        let bitangent = cross(n, t.xyz) * t.w;
        let tn = vec3<f32>(nmap.rg * 2.0 - 1.0, nmap.b);
        let world_n = normalize(t.xyz * tn.x + bitangent * (-tn.y) + n * tn.z);
        nrm = normalize(mix(n, world_n, 1.0));
        smoothness = smap.r;
        reflectance = smap.g; // F0, or 1.0+ for metals (metalness encoding)
        porosity = smap.b;
        tex_emission = smap.a;
    }
    // Caustica's metallic-shininess boost where LabPBR gives none.
    if metallic_shininess > 0.0 {
        let metal_hint = clamp(reflectance - 0.5, 0.0, 0.5) * 2.0;
        smoothness = clamp(smoothness + metallic_shininess * max(metal_hint, 0.35 * step(0.04, metallic_shininess)), 0.0, 1.0);
    }

    // ---- wetness (frame.wetness: rain smoothed by the engine) ----
    var wet = 0.0;
    if wetness {
        let near01 = 1.0 - smoothstep(0.0, max(0.01, wetness_transition_distance), length(input.position));
        wet = frame.wetness * mix(0.35, 1.0, near01);
        // Porosity governs how fast surfaces absorb and gloss over.
        wet = wet * mix(1.0, 0.55, porosity);
        smoothness = mix(smoothness, mix(smoothness, 0.95, wetness_gloss), wet);
        reflectance = mix(reflectance, max(reflectance, 0.06), wet * 0.5);
        // Dampen albedo: wet surfaces darken.
        albedo = vec4<f32>(albedo.rgb * mix(1.0, 0.72, wet), albedo.a);
    }

    // Ground rain ripples: perturb the normal of wet horizontal ground.
    if ground_rain_ripples && frame.rain > 0.01 && wet > 0.05 && n.y > 0.7 {
        let world = input.position + frame.camera_position;
        let cell = floor(world.xz * 1.7);
        let rnd = hash12(cell);
        let ph = fract(frame.time * 1.4 + rnd);
        let d = length(fract(world.xz * 1.7) - 0.5);
        let ring = sin(d * 16.0 - ph * 10.0) * exp(-3.5 * ph) * exp(-3.0 * d);
        let amp = ring * 0.12 * frame.rain * ground_ripple_strength * wet;
        nrm = normalize(nrm + vec3<f32>(amp, 0.0, amp * 0.75));
    }

    // ---- water ----
    if input.fluid == 1u {
        return caustica_water(input, albedo, nrm);
    }

    // ---- lighting (the fallback image, and the base the tracer replaces) ----
    let world_pos = input.position + frame.camera_position;
    let sun = normalize(frame.light_direction);
    let v = normalize(-input.position);

    // Sun with the shadow map, cloud shadow and weather dimming.
    var sun_vis = 0.0;
    if frame.has_shadow == 1u && dot(nrm, sun) > 0.0 {
        let sp = shadow_position(input.position + nrm * 0.02);
        sun_vis = textureSampleCompareLevel(shadow_map, shadow_sampler, sp.xy, sp.z);
    } else if dot(nrm, sun) > 0.0 {
        sun_vis = 1.0;
    }
    let cshadow = cloud_shadow(world_pos, frame.time);
    let sun_col = sun_color() * sun_vis * cshadow;
    let ndl = max(0.0, dot(nrm, sun));
    var direct = sun_col * ndl;

    // Specular from the sun (wet/glossy).
    let rough = 1.0 - smoothness;
    let spec = ggx(nrm, v, sun, rough * 0.85 + 0.1) * ndl * (reflectance + metallic_shininess * 0.1);
    direct = direct + sun_col * spec * 0.6;

    // Subsurface: foliage lets light bleed through (Caustica's SSS).
    if sss && (input.tags & 1u) != 0u {
        let back = max(0.0, dot(-nrm, sun));
        let thin = hg_phase(dot(v, sun), 0.6);
        direct = direct + sun_col * input.light.y * (back * 0.35 + thin * 0.5) * 1.2;
    }

    // Vanilla lightmap (block + sky light colour) with AO; weather greys it.
    var ambient = input.lightmap * input.ao;
    if weather_lighting {
        let dim = weather_dim();
        ambient = ambient * (1.0 - 0.3 * dim);
    }

    // Block light colour and the pack's dynamic (held) lights.
    let blc = block_light_color(input.position);
    var block_light = blc.rgb * input.light.x * input.ao;
    let dyn = dynamic_light_at(input.position);
    block_light = block_light + blc.rgb * dyn * 0.9 + vec3<f32>(1.0, 0.9, 0.7) * dyn * 0.15;
    let colored = input.colored_light;

    // The mod's lightning flash as a point light.
    let flash = lightning_light_at(nrm, input.position);

    let base = albedo.rgb * input.shade;
    var lit = base * (direct + ambient + block_light + colored + flash);

    // Emissive texels (LabPBR alpha) and the block's own light level.
    let emission_col = mix(vec3<f32>(1.0, 0.72, 0.35), vec3<f32>(1.0, 0.85, 0.6), tex_emission);
    let emis = max(tex_emission * 6.0, input.emission * 4.0) * albedo.rgb;
    lit = lit + emission_col * emis;

    // ---- surface for the post chain ----
    let smooth_out = clamp(smoothness + wet * 0.4 * wetness_gloss, 0.0, 1.0);
    set_surface(nrm, smooth_out, wet);
    set_surface_material(clamp(reflectance, 0.0, 1.0), porosity, clamp(max(tex_emission, input.emission), 0.0, 1.0), input.material);
    set_surface_albedo(albedo.rgb, input.light, input.ao);

    var alpha = 1.0;
    if input.translucent {
        alpha = albedo.a;
        if input.fluid == 1u {
            alpha = clamp(alpha + water_opacity, 0.0, 1.0);
        }
    }
    return Surface(vec4<f32>(max(lit, vec3<f32>(0.0)), alpha));
}

// ---- water ----------------------------------------------------------------
fn caustica_water(input: MaterialInput, tinted: vec4<f32>, nrm_in: vec3<f32>) -> Surface {
    // Wave normal from the shared height field.
    var n = nrm_in;
    let world = input.position + frame.camera_position;
    if water_waves {
        let e = 0.06;
        let h0 = water_wave_height(world, frame.time);
        let hx = water_wave_height(world + vec3<f32>(e, 0.0, 0.0), frame.time);
        let hz = water_wave_height(world + vec3<f32>(0.0, 0.0, e), frame.time);
        n = normalize(vec3<f32>(-(hx - h0) / e, 1.0, -(hz - h0) / e));
        if input.face != 1u {
            n = normalize(mix(nrm_in, n, 0.4));
        } else {
            n = normalize(mix(nrm_in, n, 0.85));
        }
    }
    // Rain rings also ring the wave normal.
    if water_rain_ripples && frame.rain > 0.01 && input.face == 1u {
        let cell = floor(world.xz * (3.0 * water_ripple_scale));
        let rnd = hash12(cell);
        let ph = fract(frame.time * 2.0 + rnd);
        let d = length(fract(world.xz * (3.0 * water_ripple_scale)) - 0.5);
        let ring = sin(d * 18.0 - ph * 12.0) * exp(-4.0 * ph);
        n = normalize(n + vec3<f32>(ring * 0.05 * water_ripple_strength * frame.rain, 0.0, ring * 0.04 * water_ripple_strength * frame.rain));
    }

    let v = normalize(-input.position);
    let f0 = 0.02;
    let ndv = max(0.0, dot(n, v));
    var fresnel = f0 + (1.0 - f0) * pow(1.0 - ndv, 5.0);
    fresnel = clamp(fresnel, 0.02, 1.0);

    // What lies behind the water: the opaque picture, refracted.
    let n_offset = vec2<f32>(n.x, n.z) * 14.0 / frame.resolution;
    var behind_uv = input.screen + n_offset;
    if rain_refraction && frame.rain > 0.01 {
        let wob = (hash12(floor(world.xz * 6.0) + floor(frame.time * 7.0)) - 0.5) * frame.rain;
        behind_uv = behind_uv + vec2<f32>(wob, -wob) * 0.004 * rain_refraction_strength;
    }
    behind_uv = clamp(behind_uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let behind_px = vec2<i32>(behind_uv * frame.resolution);
    let behind_col = textureLoad(opaque_color, behind_px, 0);
    let behind_depth = textureLoad(opaque_depth, behind_px, 0);
    // Linear distance to what shows behind (reversed depth, 0 at the far
    // plane) less the view distance to this water point: the path length.
    let d_behind = (1.0 - behind_depth) * max(frame.far, 1.0);
    let water_len = clamp(d_behind - length(input.position) + 0.5, 0.0, 24.0);

    // Caustica's underwater tint: blue-green absorption by depth and the
    // underwater-blue-tint option.
    let absorb = vec3<f32>(0.32, 0.12, 0.08) * (1.0 - underwater_blue_tint) + vec3<f32>(0.05, 0.16, 0.30) * underwater_blue_tint;
    let trans = exp(-absorb * water_len * 0.35);
    var seen = behind_col.rgb * trans;

    // Depth-darkening from the water-opacity option.
    seen = seen * (1.0 - water_opacity * clamp(water_len / 12.0, 0.0, 1.0));

    // Lighting the water body itself: the lightmap on the shallow bottom.
    var lit_deep = tinted.rgb * input.lightmap * input.ao;

    // Reflection: the mirror the pack's [reflection] would draw — here we use
    // the sky for a fallback and the opaque picture's upper part is already in
    // seen. In the traced path the post chain replaces this with a real ray.
    var reflect_col = caustica_sky(normalize(reflect(-v, n)), frame.time);

    var color = mix(lit_deep, reflect_col, fresnel);
    // Under camera: look up through the surface at the sky (underwater-sky).
    if frame.in_water > 0.5 && underwater_sky {
        let dist = length(input.position);
        if dist < underwater_sky_distance {
            reflect_col = caustica_sky(normalize(reflect(-v, n)), frame.time);
            color = mix(color, mix(color, reflect_col, 0.6), 1.0 - dist / max(1.0, underwater_sky_distance));
        }
    }
    // Blend what shows behind with the water body by absorption.
    color = mix(color, seen, clamp(1.0 - fresnel * 0.6, 0.0, 1.0));

    set_surface(n, 0.92, frame.in_water);
    set_surface_material(0.03, 0.0, 0.0, input.material);
    set_surface_albedo(tinted.rgb, input.light, input.ao);

    var alpha = clamp(tinted.a + water_opacity, 0.0, 1.0);
    // Deep water with full absorption reads opaque.
    alpha = clamp(max(alpha, 1.0 - exp(-water_len * 0.4)), 0.0, 1.0);
    return Surface(vec4<f32>(max(color, vec3<f32>(0.0)), alpha));
}

fn displacement(input: DisplacementInput) -> f32 {
    // Relief as geometry near the camera: the LabPBR height below/above the
    // flat face, in blocks. Without maps every corner carries the average
    // height, so a constant offset would detach faces: give no relief.
    if !parallax || !block_pbr_maps() {
        return 0.0;
    }
    let depth = (0.5 - input.height) * 0.35 * parallax_strength;
    return clamp(depth, -0.3, 0.3);
}
