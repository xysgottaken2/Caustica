// Caustica sky: weather-aware gradient, sun and moon discs with Caustica's
// angular radii and noon tilt, starfield, and the shared cloud deck. Vanilla's
// clouds, sun, moon and stars are off in the manifest: this stage replaces them.

fn sky(input: SkyInput) -> vec4<f32> {
    let dir = normalize(input.direction);
    var c = caustica_sky(dir, frame.time);

    if frame.dimension == 0 {
        // --- sun disc (own disk with Caustica's angular radius, noon tilt) ---
        // The tilt swings the disc's noontime position south by sun_noon_tilt
        // degrees: a cosmetic steering of where the sun draws, as Caustica's
        // sun-noon-south-tilt does to its own sky disk.
        let tilt = radians(sun_noon_tilt);
        // Vanilla's sun travels the +X/-X half of the sky; rotate its path
        // about the world X axis so noon sits toward +Z (south).
        var sun_dir = frame.sun_direction;
        // Time-of-day azimuth: reconstruct a tilted frame around the sun path.
        let cos_t = cos(tilt);
        let sin_t = sin(tilt);
        sun_dir = vec3<f32>(sun_dir.x, sun_dir.y * cos_t - sun_dir.z * sin_t, sun_dir.y * sin_t + sun_dir.z * cos_t);
        // (Only the drawn disc is tilted; lighting keeps frame.sun_direction.)
        let draw_sun = frame.day_time < 0.5; // day half
        if draw_sun {
            let cosang = clamp(dot(dir, normalize(sun_dir)), -1.0, 1.0);
            let ang = acos(cosang);
            let radius = radians(max(0.05, sun_radius));
            let core = 1.0 - smoothstep(radius * 0.75, radius, ang);
            let limb = 1.0 - smoothstep(radius, radius * 3.5, ang);
            let weather = select(1.0, 1.0 - 0.7 * weather_dim(), weather_lighting);
            c = c + vec3<f32>(1.0, 0.95, 0.82) * core * 14.0 * weather;
            c = c + sun_color() * limb * limb * 1.6 * weather;
        }

        // --- moon disc with the current phase ---
        let moon = normalize(frame.moon_direction);
        if moon.y > -0.05 && !draw_sun {
            let cosang = clamp(dot(dir, moon), -1.0, 1.0);
            let ang = acos(cosang);
            let radius = radians(max(0.05, moon_radius));
            // Phase shading: frame.moon_phase 0 full .. 4 new.
            let lit_frac = 1.0 - f32(frame.moon_phase) / 4.0; // 1 full .. -1 new
            // Local disc coordinates for the terminator.
            let side = normalize(cross(moon, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-4));
            let up = cross(side, moon);
            let u = dot(dir, side) / max(radius, 1e-4);
            let v = dot(dir, up) / max(radius, 1e-4);
            let r2 = u * u + v * v;
            if r2 <= 1.0 {
                let terminator = smoothstep(-0.06, 0.06, u * lit_frac + 0.0);
                let body = (1.0 - smoothstep(0.9, 1.0, sqrt(r2))) * terminator;
                // A little maria texture.
                let m = value_noise(vec2<f32>(u, v) * 4.0 + 7.3);
                let moon_col = vec3<f32>(0.86, 0.87, 0.92) * (0.82 + 0.18 * m);
                c = c + moon_col * body * 3.2;
            }
        }
    }

    // Weather dimming of the whole dome is already inside caustica_sky.
    // Return in linear light (the pack blends linearly); keep alpha 1 so the
    // world behind never shows through.
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
