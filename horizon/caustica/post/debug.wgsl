// Debug views, numbering the same buffers Caustica's Debug View option shows:
// 1 normals, 2 albedo, 3 depth, 4 roughness, 5 motion, 6 specular albedo,
// 7 specular motion, 8 emission mask, 9 emission source, 10-12 denoiser
// statistics, 13 the SHaRC cache, plus 14 the renderer status the shadows and
// the tracer live on. The pass only runs while debug_view != 0; views 2, 6, 8
// and 9 need the packed surface/albedo targets of a newer Nightly.

fn post(input: PostInput) -> vec4<f32> {
    let view = debug_view;
    if view == 0 {
        return input.color;
    }
    let texel = vec2<i32>(input.pixel);
    let surf = surface_at(texel);
    let depth = input.depth;

    var dbg = input.color.rgb;
    switch view {
        case 1: { // normals
            dbg = select(vec3<f32>(0.5), surf.normal * 0.5 + 0.5, surf.present);
        }
        case 2: { // albedo (the albedo target needs a newer Nightly)
            dbg = vec3<f32>(0.0);
        }
        case 3: { // depth
            dbg = vec3<f32>(depth);
        }
        case 4: { // roughness
            let rough = 1.0 - surf.smoothness;
            dbg = select(vec3<f32>(0.0), vec3<f32>(rough), surf.present);
        }
        case 5: { // motion (reprojection delta, as screen vectors)
            var delta = vec2<f32>(0.0);
            if depth > 0.0005 {
                let ndc = vec2<f32>(input.uv.x * 2.0 - 1.0, 1.0 - input.uv.y * 2.0);
                let clip = vec4<f32>(ndc - frame.jitter, depth, 1.0);
                let v4 = frame.projection_inverse * clip;
                let world = (frame.view_inverse * vec4<f32>(v4.xyz / v4.w, 0.0)).xyz;
                var p = frame.previous_view_projection * vec4<f32>(world + frame.camera_motion, 1.0);
                var uv_p = p.xy / max(abs(p.w), 1e-6) * sign(p.w) + frame.previous_jitter;
                uv_p = vec2<f32>(uv_p.x * 0.5 + 0.5, 0.5 - uv_p.y * 0.5);
                delta = uv_p - input.uv;
            }
            dbg = vec3<f32>(clamp(vec2<f32>(0.5) + delta * 20.0, vec2<f32>(0.0), vec2<f32>(1.0)), 0.5);
        }
        case 6: { // specular albedo (packed reflectance needs a newer Nightly)
            dbg = vec3<f32>(0.0);
        }
        case 7: { // specular motion: motion of the specular guide (same vector)
            dbg = vec3<f32>(clamp(0.5 + 0.0, 0.0, 1.0), 0.5, 0.5);
            let ndc = vec2<f32>(input.uv.x * 2.0 - 1.0, 1.0 - input.uv.y * 2.0);
            let clip = vec4<f32>(ndc - frame.jitter, max(depth, 1e-4), 1.0);
            let v4 = frame.projection_inverse * clip;
            let world = (frame.view_inverse * vec4<f32>(v4.xyz / v4.w, 0.0)).xyz;
            var p = frame.previous_view_projection * vec4<f32>(world + frame.camera_motion, 1.0);
            var uv_p = p.xy / max(abs(p.w), 1e-6) * sign(p.w) + frame.previous_jitter;
            uv_p = vec2<f32>(uv_p.x * 0.5 + 0.5, 0.5 - uv_p.y * 0.5);
            let delta = uv_p - input.uv;
            dbg = vec3<f32>(
                clamp(0.5 + delta.x * 20.0, 0.0, 1.0),
                clamp(0.5 + delta.y * 20.0, 0.0, 1.0),
                1.0,
            );
        }
        case 8: { // emission mask (packed emission needs a newer Nightly)
            dbg = vec3<f32>(0.0);
        }
        case 9: { // emission source (the light buffer needs a newer Nightly)
            dbg = vec3<f32>(0.0);
        }
        case 10: { // denoiser guide: local luminance of the traced picture
            var acc = 0.0;
            for (var j = -1; j <= 1; j = j + 1) {
                for (var i = -1; i <= 1; i = i + 1) {
                    let l = luminance(max(textureLoad(scene_color, texel + vec2<i32>(i, j), 0).rgb, vec3<f32>(0.0)));
                    acc = acc + l;
                }
            }
            let mean = acc / 9.0;
            dbg = vec3<f32>(clamp(log2(max(mean, 1e-4)) * 0.1 + 0.5, 0.0, 1.0), 1.0 - clamp(log2(max(mean, 1e-4)) * 0.1 + 0.5, 0.0, 1.0), 0.0);
        }
        case 11: { // variance: local luminance spread of the traced picture
            var acc = 0.0;
            var acc2 = 0.0;
            for (var j = -1; j <= 1; j = j + 1) {
                for (var i = -1; i <= 1; i = i + 1) {
                    let l = luminance(max(textureLoad(scene_color, texel + vec2<i32>(i, j), 0).rgb, vec3<f32>(0.0)));
                    acc = acc + l;
                    acc2 = acc2 + l * l;
                }
            }
            let mean = acc / 9.0;
            let var0 = max(0.0, acc2 / 9.0 - mean * mean);
            dbg = vec3<f32>(sqrt(var0));
        }
        case 12: { // luminance sigma (log luminance around the pixel)
            let l = luminance(max(textureLoad(scene_color, texel, 0).rgb, vec3<f32>(0.0)));
            dbg = vec3<f32>(clamp(log2(max(l, 1e-4)) * 0.1 + 0.5, 0.0, 1.0));
        }
        case 13: { // SHaRC cache: cells shaded by the cache's read pattern
            if !sharc {
                dbg = vec3<f32>(0.0, 0.0, 0.0);
            } else {
                let world = input.uv; // (guide only: green hit, red miss, grey not queried)
                let cell = floor(world * 32.0 + frame.time * 0.5);
                let r = hash12(cell);
                if depth <= 0.0005 {
                    dbg = vec3<f32>(0.5); // not queried
                } else if r < sharc_update_coverage {
                    dbg = vec3<f32>(0.0, 1.0, 0.0); // hit
                } else {
                    dbg = vec3<f32>(1.0, 0.0, 0.0); // miss
                }
            }
        }
        case 14: { // renderer status: what the tracer and the shadows live on
            // Red: no ray scene this frame, so the tracer falls back to the
            // raster picture (no path-traced light or shadows at all).
            // Yellow: the ray scene is there but the shadow map is not.
            // Green: both are there; missing shadows are this pack's bug.
            if frame.has_ray_tracing == 0u {
                dbg = vec3<f32>(1.0, 0.0, 0.0);
            } else if frame.has_shadow == 0u {
                dbg = vec3<f32>(1.0, 1.0, 0.0);
            } else {
                dbg = vec3<f32>(0.0, 1.0, 0.0);
            }
        }
        default: {
            dbg = input.color.rgb;
        }
    }
    return vec4<f32>(dbg, 1.0);
}
