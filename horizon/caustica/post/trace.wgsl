// Caustica path trace: replaces the world's picture with a traced relight.
// Primary camera rays over up to `spp` samples, `max_bounces` bounces of GI,
// next-event estimation to the sun and to the block light sources
// (ray_lights), the mod's lightning flash as a point light, weather-dimmed
// sun, cloud shadows, SSS on foliage tags, and the pack's sky on misses.
// While the game doesn't trace (frame.has_ray_tracing == 0) it passes the
// rasterized picture through untouched.

// Direct light at a hit: sun + NEE over the nearby block lights + flash.
fn direct_light(pos: vec3<f32>, n: vec3<f32>, v: vec3<f32>, smoothness: f32, tags: u32) -> vec3<f32> {
    let world_pos = pos + frame.camera_position;
    let sun = normalize(frame.light_direction);
    var out = vec3<f32>(0.0);

    let ndl = dot(n, sun);
    if ndl > 0.0 {
        var visible = 1.0;
        if trace_any(pos + n * 0.02, sun, min(frame.ray_distance, 512.0)) {
            visible = 0.0;
        }
        let cshadow = cloud_shadow(world_pos, frame.time);
        let sun_col = sun_color() * visible * cshadow;
        out = out + sun_col * ndl;
        let rough = 1.0 - smoothness;
        out = out + sun_col * ggx(n, v, sun, clamp(rough, 0.04, 1.0)) * ndl * (0.04 + metallic_shininess * 0.3) * 2.0;
        if sss && (tags & 1u) != 0u {
            let back = max(0.0, dot(-n, sun));
            out = out + sun_col * hg_phase(dot(v, sun), 0.65) * (back * 0.4 + 0.35) * 1.4;
        }
    }

    // NEE over the light sources around the point (ray_lights_near).
    let range = ray_lights_near(pos);
    // Nearest 4 lights: each one is a shadow ray per shade, and the light
    // list's worst case (16) is what made torch-heavy scenes crawl.
    let count = min(range.y, 4u);
    for (var i = 0u; i < count; i = i + 1u) {
        let idx = ray_light_at(range.x + i);
        if idx == 0xffffffffu {
            continue;
        }
        let light = ray_light(idx);
        if light.level <= 0.0 {
            continue;
        }
        var to_l = light.position - pos;
        let d2 = dot(to_l, to_l);
        if d2 < 0.05 {
            continue;
        }
        let d = sqrt(d2);
        to_l = to_l / d;
        let facing = max(0.0, dot(n, to_l));
        if facing <= 0.0 {
            continue;
        }
        let falloff = clamp(1.0 - d / (light.level + 1.0), 0.0, 1.0);
        if falloff <= 0.0 {
            continue;
        }
        // Stop short of the source block itself (a full glowing cube would
        // stop the ray at its own face): the traced_lights trick.
        let entry = max(0.4, d - 0.55);
        if trace_any(pos + n * 0.02, to_l, entry) {
            continue;
        }
        let strength = falloff * falloff * facing * (light.level / 15.0);
        out = out + light.color * strength * 4.0;
    }

    out = out + lightning_light_at(n, pos);
    return out;
}

fn shade_hit(hit: RayHit, v: vec3<f32>) -> vec3<f32> {
    if hit.distance < 0.0 {
        return vec3<f32>(0.0);
    }
    let n = hit.normal;

    // Base albedo in linear light with the face shade folded in.
    var albedo = hit.albedo.rgb * hit.tint.rgb;
    if !hit.entity {
        albedo = albedo * hit.shade;
    }

    var smoothness = 0.1;
    if !hit.entity && block_pbr_maps() {
        let smap = hit_specular_map(hit);
        smoothness = smap.r;
    }
    if wetness && frame.wetness > 0.01 {
        smoothness = mix(smoothness, 0.95, frame.wetness * wetness_gloss * 0.6);
        albedo = albedo * mix(1.0, 0.78, frame.wetness);
    }

    // Ambient: sky around the hit, gated by AO and the baked sky light.
    let sky_amb = ambient_sky() * hit.ao * (0.25 + 0.75 * hit.light.y);
    let baked_block = hit.light.x * hit.ao * 0.55;

    let direct = direct_light(hit.position, n, v, smoothness, hit.tags);
    let dyn = dynamic_light_at(hit.position);
    let blc_dyn = vec3<f32>(1.0, 0.86, 0.62) * dyn;

    var color = albedo * (direct + sky_amb + blc_dyn) + albedo * baked_block;
    if hit.emission > 0.0 {
        color = color + albedo * hit.emission * 6.0 * vec3<f32>(1.0, 0.8, 0.55);
    }
    return color;
}

fn post(input: PostInput) -> vec4<f32> {
    // Fallback without ray tracing: keep the rasterized picture.
    if frame.has_ray_tracing == 0u {
        return input.color;
    }

    let res = frame.resolution;
    var layers = RAY_SOLID | RAY_TRANSLUCENT;
    if entities {
        layers = layers | RAY_ENTITY;
    }

    // Blue-noise seed for this pixel; evolves per sample and bounce.
    var rand = textureSample(noise, noise_sampler, input.pixel / 64.0).xy;
    let base_noise = rand;

    var total = vec3<f32>(0.0);
    let samples = clamp(spp, 1, 8);
    for (var s = 0; s < samples; s = s + 1) {
        rand = fract(rand * 1.13 + vec2<f32>(0.7548, 0.5698) + 0.001 * f32(s));
        let ofs = fract(base_noise + vec2<f32>(f32(s) * 0.37, f32(s) * 0.61) + 0.5) - 0.5;
        let uv = input.uv + ofs / res;

        // The primary ray: through the pixel (jittered sub-sample), from the
        // camera at the camera-relative origin. Sky pixels take the direct
        // view direction (depth 0 is the far plane).
        var dir: vec3<f32>;
        if input.depth <= 0.0005 {
            dir = horizon_view_direction(uv);
        } else {
            dir = normalize(view_position(uv, input.depth));
        }

        var radiance = vec3<f32>(0.0);
        var throughput = vec3<f32>(1.0);
        var o = vec3<f32>(0.0);
        var d = dir;
        let max_b = clamp(max_bounces, 1, 8);
        let ray_layers = layers;

        for (var b = 0; b < max_b; b = b + 1) {
            let use_layers = select(ray_layers, RAY_SOLID | RAY_TRANSLUCENT, b > 0);
            let hit = trace_layers(o, d, min(frame.ray_distance, 384.0), use_layers);
            if hit.distance < 0.0 {
                radiance = radiance + throughput * caustica_sky(d, frame.time);
                break;
            }
            if hit.translucent && hit.fluid == 1u {
                // Water: probabilistic fresnel split, refraction tinted.
                let n = hit.normal;
                let ndv = clamp(dot(-d, n), 0.0, 1.0);
                let fres = clamp(0.02 + 0.98 * pow(1.0 - ndv, 5.0), 0.02, 1.0);
                let r = fract(rand.x + f32(b) * 0.31 + f32(s) * 0.17);
                if r < fres {
                    d = reflect(d, n);
                    o = hit.position + n * 0.02;
                    throughput = throughput * vec3<f32>(0.95, 0.97, 1.0);
                } else {
                    let refr = refract(d, n, 0.752);
                    let dir2 = select(d, refr, dot(refr, refr) > 1e-6);
                    throughput = throughput * vec3<f32>(0.6, 0.78, 0.9);
                    d = normalize(dir2);
                    o = hit.position - n * 0.02;
                }
                rand = fract(rand * 1.13 + 0.271);
                continue;
            }

            radiance = radiance + throughput * shade_hit(hit, -d);

            // SHaRC approximation: after the start bounce the tail is served
            // by a coarse world cache of sky ambient instead of tracing on.
            if sharc && b >= sharc_start_bounce {
                if length(hit.position) <= sharc_max_distance {
                    let amb = ambient_sky() * hit.light.y * sharc_strength;
                    let cell = floor((hit.position + frame.camera_position) / max(1.0, sharc_cell_size));
                    let wobble = (hash13(cell) - 0.5) * sharc_temporal_blend;
                    radiance = radiance + throughput * amb * (0.6 + 0.4 * hit.ao) * (1.0 + wobble);
                    break;
                }
            }

            // Cosine-weighted diffuse bounce with the albedo as weight.
            let r2 = fract(rand.x + 0.618033 * f32(b + 1));
            let r3 = fract(rand.y + 0.754877 * f32(b + 1));
            let bounce = cosine_hemisphere(hit.normal, r2, r3);
            throughput = throughput * hit.albedo.rgb * hit.tint.rgb;
            if luminance(throughput) < 0.01 {
                break;
            }
            d = bounce;
            o = hit.position + hit.normal * 0.02;
            rand = fract(rand * 1.13 + 0.271);
        }
        total = total + radiance;
    }

    var color = total / f32(samples);
    color = max(color, vec3<f32>(0.0));
    if any(color != color) {
        color = vec3<f32>(0.0);
    }
    color = min(color, vec3<f32>(65000.0));
    return vec4<f32>(color, 1.0);
}
