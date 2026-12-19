// Caustica port for Horizon — shared definitions: every option override (the
// manifest's [[options]] ids) and the helpers the stages share.

// ---------------------------------------------------------------- options
override spp: i32 = 1;
override max_bounces: i32 = 4;
override denoiser: bool = true;
override debug_view: i32 = 0;

override weather_lighting: bool = true;
override sss: bool = true;
override held_item_light: bool = true;
override metallic_shininess: f32 = 0.0;
override entities: bool = true;
override entities_glow: bool = true;
override hand_traced: bool = false;

override clouds: bool = true;
override cloud_style: u32 = 0u; // 0 classic, 1 volumetric
override cloud_height: f32 = 320.0;
override cloud_coverage: f32 = 0.55;
override cloud_thickness: f32 = 0.5;
override cloud_opacity: f32 = 0.9;
override cloud_shadow_strength: f32 = 0.75;
override rain_cloud_response: bool = true;
override rain_cloud_density: f32 = 0.5;
override sun_radius: f32 = 0.6;
override moon_radius: f32 = 1.5;
override sun_noon_tilt: f32 = 30.0;

override water_waves: bool = true;
override water_wave_strength: f32 = 1.0;
override water_wave_speed: f32 = 1.0;
override water_wave_detail: i32 = 7;
override water_opacity: f32 = 0.0;
override water_rain_ripples: bool = true;
override water_ripple_scale: f32 = 0.65;
override water_ripple_strength: f32 = 1.0;
override ground_rain_ripples: bool = true;
override ground_ripple_strength: f32 = 1.0;
override rain_refraction: bool = true;
override rain_refraction_strength: f32 = 2.0;
override underwater_haze: bool = true;
override underwater_haze_strength: f32 = 0.1;
override underwater_blue_tint: f32 = 0.5;
override underwater_sky: bool = true;
override underwater_sky_distance: f32 = 128.0;

override parallax: bool = true;
override parallax_strength: f32 = 1.0;
override parallax_smoothing: bool = true;
override parallax_distance: f32 = 64.0;
override parallax_quality: f32 = 1.0;
override wetness: bool = true;
override wetness_wet_seconds: f32 = 5.0;
override wetness_dry_seconds: f32 = 30.0;
override wetness_gloss: f32 = 1.0;
override wetness_transition_distance: f32 = 6.0;

override fog: bool = false;
override fog_density: f32 = 0.1;
override fog_distance: f32 = 160.0;
override fog_anisotropy: f32 = 0.55;
override fog_height_falloff: f32 = 0.0;
override fog_biome_tint: f32 = 1.0;

override exposure_mode: u32 = 0u; // 0 auto, 1 manual
override manual_ev: f32 = 0.0;
override exposure_key: f32 = 0.18;
override min_ev: f32 = -1.5;
override max_ev: f32 = 4.0;
override adapt_up: f32 = 0.12;
override adapt_down: f32 = 0.35;
override exposure_bias: f32 = 0.0;

override tonemap_operator: u32 = 0u; // agx, pbr_neutral, aces, filmic, linear, psychov
override gamma: f32 = 1.0;
override saturation: f32 = 1.0;
override contrast: f32 = 1.0;

override bloom: bool = true;
override bloom_quality: u32 = 2u; // low, medium, high, ultra
override bloom_intensity: f32 = 0.15;
override bloom_threshold: f32 = 1.0;
override bloom_soft_knee: f32 = 0.5;
override bloom_radius: f32 = 0.65;
override bloom_color_influence: f32 = 1.0;

override dof: bool = false;
override dof_focus_mode: u32 = 0u; // manual, auto
override dof_focal_distance: f32 = 16.0;
override dof_aperture: f32 = 2.8;
override dof_focal_length: f32 = 50.0;
override dof_max_blur: f32 = 16.0;

override sharc: bool = false;
override sharc_cell_size: f32 = 2.0;
override sharc_update_coverage: f32 = 0.35;
override sharc_temporal_blend: f32 = 0.125;
override sharc_start_bounce: i32 = 2;
override sharc_strength: f32 = 1.0;
override sharc_max_distance: f32 = 96.0;
override sharc_frame_lifetime: i32 = 120;
override sharc_normal_threshold: f32 = 0.35;
override sharc_stable_frames: i32 = 1;

// ---------------------------------------------------------------- constants
const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

// ------------------------------------------------------------------ hashing
fn hash11(p_in: f32) -> f32 {
    var p = fract(p_in * 0.1031);
    p = p * (p + 33.33);
    p = p + p;
    return fract(p);
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.xyx) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn hash13(p: vec3<f32>) -> f32 {
    var p3 = fract(p * 0.1031);
    p3 = p3 + dot(p3, p3.zyx + 31.32);
    return fract((p3.x + p3.y) * p3.z);
}

fn hash32(p: vec2<f32>) -> vec3<f32> {
    var p3 = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yxz + 33.33);
    return fract((p3.xxy + p3.yzz) * p3.zyx);
}

// A rotation used to decorrelate the a-trous wavelet kernel.
fn vogel_disk(i: i32, n: i32, phi: f32) -> vec2<f32> {
    let fi = f32(i);
    let fn0 = f32(n);
    let r = sqrt((fi + 0.5) / fn0);
    let theta = fi * 2.39996323 + phi;
    return vec2<f32>(cos(theta), sin(theta)) * r;
}

// ------------------------------------------------------------- value noise
fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash12(i + vec2<f32>(0.0, 0.0));
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn value_noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let n000 = hash13(i + vec3<f32>(0.0, 0.0, 0.0));
    let n100 = hash13(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash13(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash13(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash13(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash13(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash13(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash13(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(
        mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y),
        mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y),
        u.z,
    );
}

fn fbm2(p0: vec2<f32>, octaves: i32) -> f32 {
    var p = p0;
    var amp = 0.5;
    var sum = 0.0;
    for (var i = 0; i < octaves; i = i + 1) {
        sum = sum + amp * value_noise(p);
        p = p * 2.03 + vec2<f32>(17.3, 9.1);
        amp = amp * 0.5;
    }
    return sum;
}

// -------------------------------------------------- direction/shading utils
fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn cosine_hemisphere(n: vec3<f32>, r1: f32, r2: f32) -> vec3<f32> {
    let phi = TAU * r1;
    let a = sqrt(r2);
    let local = vec3<f32>(cos(phi) * a, sin(phi) * a, sqrt(max(0.0, 1.0 - r2)));
    let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(n.z) < 0.999);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return normalize(t * local.x + b * local.y + n * local.z);
}

// Henyey-Greenstein phase.
fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = 1.0 + g2 - 2.0 * g * cos_theta;
    return (1.0 - g2) / (4.0 * PI * max(0.0001, denom * sqrt(max(0.0001, denom))));
}

// GGX distribution for specular highlights.
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32) -> f32 {
    let h = normalize(v + l);
    let a = max(0.02, roughness * roughness);
    let a2 = a * a;
    let nh = max(0.0, dot(n, h));
    let d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / max(1e-4, PI * d * d);
}

// ------------------------------------------------------------- weather look
// How strongly the weather dims direct sunlight, 0 clear .. 1 storm.
fn weather_dim() -> f32 {
    return clamp(frame.rain * 0.85 + frame.thunder * 0.15, 0.0, 1.0);
}

// Caustica's direct sun colour: warm at a low sun, dimmed and greyed by rain.
fn sun_color() -> vec3<f32> {
    let day = frame.day_time;
    // Height of the sun: 1 at noon, 0 at the horizon.
    let sun_up = clamp(frame.sun_direction.y, -1.0, 1.0);
    let up01 = clamp(sun_up, 0.0, 1.0);
    // Warm gold when low, neutral white when high.
    let low = 1.0 - smoothstep(0.0, 0.35, sun_up);
    var c = mix(vec3<f32>(1.0, 0.98, 0.94), vec3<f32>(1.0, 0.62, 0.28), low * 0.85);
    // Night: the moon lights instead (cool, dim) — the shadow already follows
    // light_direction; here we scale by what the sun disc gives.
    let night = smoothstep(0.0, -0.12, sun_up);
    c = mix(c, vec3<f32>(0.35, 0.45, 0.75) * 0.16, night);
    // Sky occlusion of the disc light: fade at the horizon.
    let horizon_fade = smoothstep(-0.06, 0.12, sun_up);
    var strength = mix(0.06, 1.0, horizon_fade);
    if weather_lighting {
        let dim = weather_dim();
        c = mix(c, mix(c, vec3<f32>(luminance(c)), 0.7) * 0.45, dim);
        strength = strength * (1.0 - 0.55 * dim);
    }
    // Keep day (unused) available for grading parity with the original.
    let _day = day;
    return c * strength;
}

// The ambient sky light caustica gives open surfaces: the sky's own colour.
fn ambient_sky() -> vec3<f32> {
    var c = frame.sky_color * 1.0;
    if weather_lighting {
        let dim = weather_dim();
        c = mix(c, mix(c, vec3<f32>(luminance(c)) * 0.85, 0.6), dim * 0.7);
    }
    return c;
}

// Block-light helpers shared by every stage. frame.dynamic_lights names the
// held/dropped light-giving items; the pack scales them by held_item_light.
fn dynamic_light_at(pos: vec3<f32>) -> f32 {
    if !held_item_light {
        return 0.0;
    }
    var sum = 0.0;
    let count = frame.dynamic_light_count;
    for (var i = 0u; i < count; i = i + 1u) {
        let l = frame.dynamic_lights[i];
        if l.w <= 0.0 {
            continue;
        }
        let d = length(l.xyz - pos);
        if d < l.w {
            sum = sum + (1.0 - d / max(0.001, l.w)) * (l.w / 15.0);
        }
    }
    return min(sum, 1.5);
}

// ------------------------------------------------------------- water waves
// World-space wave height of the water surface (blocks), shared by the vertex
// stage (geometry), material (normals) and the tracer (ray normals).
fn water_wave_height(world_pos: vec3<f32>, t: f32) -> f32 {
    if !water_waves {
        return 0.0;
    }
    var amp = 0.06 * water_wave_strength;
    var freq = 0.45;
    var speed = 1.1 * water_wave_speed;
    var sum = 0.0;
    var octaves = water_wave_detail;
    if octaves > 7 {
        octaves = 7;
    }
    var p = world_pos.xz;
    for (var i = 0; i < 7; i = i + 1) {
        if i >= octaves {
            break;
        }
        let phase = dot(p, vec2<f32>(0.8, 0.6)) * freq + t * speed + f32(i) * 1.7;
        sum = sum + sin(phase) * amp;
        p = vec2<f32>(p.y, -p.x) * 1.7;
        amp = amp * 0.55;
        freq = freq * 2.1;
        speed = speed * 1.35;
    }
    // Rain rings on the water surface.
    if water_rain_ripples && frame.rain > 0.01 {
        let cell = floor(world_pos.xz * (2.0 * water_ripple_scale));
        let rnd = hash12(cell);
        let ph = fract(t * 1.6 + rnd);
        let d = length(fract(world_pos.xz * (2.0 * water_ripple_scale)) - 0.5);
        let ring = sin((d * 14.0 - ph * 9.0)) * exp(-3.0 * ph) * exp(-2.5 * d);
        sum = sum + ring * 0.02 * water_ripple_strength * frame.rain;
    }
    return sum;
}

// --------------------------------------------------------------- exposure
// The grade pass maps scene light through the EV the adapt pass left in
// lum_state.x. This helper turns the metered average luminance into an EV.
fn ev_from_lum(lum: f32) -> f32 {
    let key = max(0.005, exposure_key);
    return clamp(log2(max(lum, 1e-5) / key), min_ev, max_ev);
}

// -------------------------------------------------------------- lightning
// The mod writes frame.mods: mods[0] = (x, y, z, age_seconds) of the strike in
// world blocks (age < 0: none), mods[1].x = configured intensity.
fn lightning_pulse() -> f32 {
    let m0 = frame.mods[0];
    let age = m0.w;
    if age < 0.0 || age > 0.6 {
        return 0.0;
    }
    let intensity = max(0.0, frame.mods[1].x);
    // RtLightning's compact double-flash envelope, replicated in WGSL.
    var pulse = 0.0;
    if age < 0.0234 {
        pulse = 1.0;
    } else if age < 0.0504 {
        pulse = 0.08;
    } else if age < 0.0828 {
        pulse = 0.62;
    } else if age < 0.108 {
        pulse = 0.04;
    } else {
        pulse = 0.28 * (1.0 - (age - 0.108) / 0.072);
    }
    let weather_scale = 0.75 + 0.25 * clamp(frame.rain, 0.0, 1.0);
    return max(0.0, pulse * intensity * weather_scale);
}

// World position of the mod's strike (camera-relative), valid while
// lightning_pulse() is above 0.
fn lightning_position() -> vec3<f32> {
    return frame.mods[0].xyz - frame.camera_position;
}

// Direct lightning light at a surface point (the flash as a local point light).
fn lightning_light_at(n: vec3<f32>, pos: vec3<f32>) -> vec3<f32> {
    let pulse = lightning_pulse();
    if pulse <= 0.0 {
        return vec3<f32>(0.0);
    }
    let to_light = lightning_position() - pos;
    let d2 = max(1.0, dot(to_light, to_light));
    let l = normalize(to_light);
    let facing = max(0.0, dot(n, l));
    return vec3<f32>(0.85, 0.9, 1.0) * pulse * 24.0 * facing / d2;
}

// ------------------------------------------------------------ cloud cover
// The cloud deck's coverage at a world column: 0 clear .. 1 overcast. Shared
// by the sky (drawn deck), the tracer (sky rays) and cloud shadows.
fn cloud_cover_at(world_xz: vec2<f32>, t: f32) -> f32 {
    if !clouds {
        return 0.0;
    }
    var cover = cloud_coverage;
    if rain_cloud_response {
        cover = cover + frame.rain * rain_cloud_density * 0.4;
    }
    cover = clamp(cover, 0.0, 1.0);
    let drift = vec2<f32>(t * 0.006, t * 0.004);
    var n = fbm2(world_xz * 0.012 + drift, 4);
    if cloud_style == 1u {
        n = fbm2(world_xz * 0.02 + drift * 1.5, 5);
    } else {
        // Classic: blocky cells like Minecraft's cloud layer.
        let cell = floor(world_xz * 0.125 + drift) * 0.125;
        n = step(0.5, fbm2(cell * 8.0, 2));
        n = n * 0.75 + fbm2(world_xz * 0.01 + drift, 2) * 0.25;
    }
    let thr = 1.0 - cover;
    return clamp((n - thr) / max(0.05, cover * 0.9), 0.0, 1.0);
}

// Cloud shadow on a surface point: how much the deck between it and the sun
// dims the sun. Follows the sun's slant to the deck at cloud_height.
fn cloud_shadow(world_pos: vec3<f32>, t: f32) -> f32 {
    if !clouds || cloud_shadow_strength <= 0.0 {
        return 1.0;
    }
    let sun = frame.sun_direction;
    if sun.y <= 0.02 {
        return 1.0;
    }
    let world = world_pos + frame.camera_position;
    let to_deck = (cloud_height - world.y) / sun.y;
    if to_deck < 0.0 {
        return 1.0;
    }
    let hit = world.xz + sun.xz * to_deck;
    let cover = cloud_cover_at(hit, t);
    return 1.0 - cover * cloud_shadow_strength;
}

// ------------------------------------------------------------- sky colour
// The pack's sky, evaluated for a direction: used by the sky stage and by the
// tracer on misses (so reflections and ambient match the drawn sky).
fn caustica_sky(dir: vec3<f32>, t: f32) -> vec3<f32> {
    var c: vec3<f32>;
    if frame.dimension == -1 {
        // Nether: a low, hot haze with no sky light.
        let up = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
        c = mix(vec3<f32>(0.09, 0.03, 0.02), vec3<f32>(0.35, 0.12, 0.05), pow(up, 1.5));
        let ember = value_noise(dir.xz * 8.0 + vec2<f32>(t * 0.1, 0.0));
        c = c + vec3<f32>(0.25, 0.08, 0.02) * ember * ember * 0.35 * clamp(dir.y + 0.3, 0.0, 1.0);
        return c;
    }
    if frame.dimension == 1 {
        // End: the void, faintly purple, with the starfield showing through.
        let up = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
        c = mix(vec3<f32>(0.02, 0.01, 0.045), vec3<f32>(0.08, 0.04, 0.14), up);
        c = c + vec3<f32>(0.05, 0.03, 0.1) * pow(clamp(dir.y, 0.0, 1.0), 3.0);
        return c;
    }

    // Overworld.
    c = frame.sky_color;
    // Horizon lift toward the vanilla sunrise/sunset band the fog carries.
    let horizon = exp(-abs(dir.y) * 4.0);
    let dusk = 1.0 - smoothstep(0.0, 0.3, abs(frame.sun_direction.y));
    c = mix(c, mix(c, vec3<f32>(1.0, 0.55, 0.3), 0.65), horizon * dusk * 0.6);
    // Slight vertical gradient: deeper blue at the zenith.
    c = mix(c, c * vec3<f32>(0.75, 0.85, 1.25), clamp(dir.y, 0.0, 1.0) * 0.4);

    // Stars (hidden by rain and by day) — drawn by the sky stage too.
    let night = smoothstep(0.0, -0.08, frame.sun_direction.y);
    if night > 0.0 && dir.y > -0.05 {
        let star = floor(dir * 160.0);
        let rnd = hash13(star);
        let twinkle = 0.75 + 0.25 * sin(t * 3.0 + rnd * 40.0);
        let star_i = step(0.997, rnd) * twinkle * (1.0 - frame.rain);
        c = c + vec3<f32>(0.9, 0.95, 1.0) * star_i * night * 1.6 * smoothstep(0.0, 0.1, dir.y);
    }

    // Sun glow around the disc (the disc itself is drawn by the sky stage).
    let sun_dot = dot(dir, frame.sun_direction);
    if frame.sun_direction.y > -0.2 {
        let glow = pow(clamp(sun_dot, 0.0, 1.0), 220.0) * 0.9 + pow(clamp(sun_dot, 0.0, 1.0), 8.0) * 0.12;
        c = c + sun_color() * glow * 3.0;
    }
    // Moon glow.
    let moon_dot = dot(dir, frame.moon_direction);
    if frame.moon_direction.y > 0.0 {
        c = c + vec3<f32>(0.7, 0.75, 0.9) * pow(clamp(moon_dot, 0.0, 1.0), 400.0) * 0.8 * frame.moon_direction.y;
    }

    // Weather: the whole sky greys and darkens while it rains.
    if weather_lighting {
        let dim = weather_dim();
        let grey = vec3<f32>(luminance(c));
        c = mix(c, grey * vec3<f32>(0.85, 0.87, 0.92), dim * 0.75);
        c = c * (1.0 - 0.35 * dim);
    }

    // The cloud deck, seen from below or from the side along the ray.
    if clouds && abs(dir.y) > 0.003 {
        let world = frame.camera_position;
        let plane_y = cloud_height;
        let denom = dir.y;
        let tt = (plane_y - world.y) / denom;
        if tt > 0.0 && tt < fog_distance * 4.0 {
            let hitp = world + dir * tt;
            let cover = cloud_cover_at(hitp.xz, t);
            let thick = cloud_thickness;
            if cover > 0.001 {
                var cloud_col = vec3<f32>(1.0, 1.0, 1.05) * 1.1;
                if weather_lighting {
                    let dim = weather_dim();
                    cloud_col = mix(cloud_col, vec3<f32>(0.42, 0.44, 0.5), dim * 0.85);
                }
                // Cheap self-shading: sunlit tops, darker bases.
                let sun_side = clamp(0.5 + 0.5 * frame.sun_direction.y, 0.0, 1.0);
                cloud_col = cloud_col * mix(0.55, 1.15, sun_side) * mix(0.7, 1.0, 1.0 - cloud_thickness * cover);
                let fade = exp(-tt * 0.0009);
                let a = clamp(cover * cloud_opacity, 0.0, 1.0) * fade;
                c = mix(c, cloud_col, a);
            }
        }
    }

    // The mod's flash lights the sky around the strike.
    let pulse = lightning_pulse();
    if pulse > 0.0 {
        let to_strike = normalize(lightning_position() - vec3<f32>(0.0));
        let align = pow(clamp(dot(dir, to_strike) * 0.5 + 0.5, 0.0, 1.0), 6.0);
        c = c + vec3<f32>(0.75, 0.82, 1.0) * pulse * align * 1.4;
    }
    return c;
}
