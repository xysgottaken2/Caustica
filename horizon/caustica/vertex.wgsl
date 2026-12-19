// Caustica water waves: the water surface's top corners move with the wave
// field from common.wgsl. Geometry motion shades through the normals the wave
// slope gives the material stage, and the tracer's rays meet the displaced
// surface because the scene is rebuilt with this displacement.

fn vertex(input: VertexInput) -> vec3<f32> {
    // Only water tops wave; lava and dry surfaces stay put.
    if input.fluid != 1u {
        return input.position;
    }
    // Wave height fades near the horizontal faces (sides keep their shoreline).
    if input.face != 1u {
        // Sides get a gentler, shallower wave so walls do not gap.
        let world = input.position + frame.camera_position;
        let h = water_wave_height(world, frame.time) * 0.35;
        return vec3<f32>(input.position.x, input.position.y + h * 0.5, input.position.z);
    }
    let world = input.position + frame.camera_position;
    let h = water_wave_height(world, frame.time);
    return vec3<f32>(input.position.x, input.position.y + h, input.position.z);
}
