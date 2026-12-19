// Caustica weather: rain and snow streaks dimmed by the storm's light, as the
// original's weather lighting dims precipitation to match the grey sky.

fn weather(input: WeatherInput) -> vec4<f32> {
    var col = input.color;
    if weather_lighting {
        let dim = weather_dim();
        // The streaks pick up the grey, darkened storm light.
        let grey = vec3<f32>(luminance(col.rgb));
        col = vec4<f32>(mix(col.rgb, mix(col.rgb, grey * 0.8, 0.7), dim * 0.8), col.a);
        col = vec4<f32>(col.rgb * (1.0 - 0.35 * dim), col.a);
    }
    // Light the streak with the light at its point (vanilla's lightmap).
    // input.light carries block/sky; the frame's light colour scales it.
    let light_factor = 0.6 + 0.4 * clamp(input.light.y, 0.0, 1.0);
    col = vec4<f32>(col.rgb * light_factor, col.a);
    return col;
}
