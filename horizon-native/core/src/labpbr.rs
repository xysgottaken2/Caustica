// SPDX-License-Identifier: LGPL-3.0-or-later

use crate::terrain::srgb_to_linear;

const METAL_N: [[f32; 3]; 8] = [
    [2.9114, 2.9497, 2.5845],
    [0.18299, 0.42108, 1.3734],
    [1.3456, 0.96521, 0.61722],
    [3.1071, 3.1812, 2.3230],
    [0.27105, 0.67693, 1.3164],
    [1.9100, 1.8300, 1.4400],
    [2.3757, 2.0847, 1.8453],
    [0.15943, 0.14512, 0.13547],
];
const METAL_K: [[f32; 3]; 8] = [
    [3.0893, 2.9318, 2.7670],
    [3.4242, 2.3459, 1.7704],
    [7.4746, 6.3995, 5.3031],
    [3.3314, 3.3291, 3.1350],
    [3.6092, 2.6248, 2.2921],
    [3.5100, 3.4000, 3.1800],
    [4.2655, 3.7153, 3.1365],
    [3.9291, 3.1900, 2.3808],
];

/// Converts a LabPBR 1.3 texel into the original Caustica surface0 and surface1 layouts.
pub fn decode(spec: [u8; 4], albedo: [u8; 3], transmission: f32) -> [[u8; 4]; 2] {
    let [r, g, b, a] = spec;
    let smoothness = f32::from(r) / 255.0;
    let alpha = (1.0 - smoothness).powi(2);
    let f0 = match g {
        0..230 => [f32::from(g) / 255.0; 3],
        230..238 => {
            let i = usize::from(g - 230);
            std::array::from_fn(|ch| {
                let (n, k) = (METAL_N[i][ch], METAL_K[i][ch]);
                ((n - 1.0).powi(2) + k * k) / ((n + 1.0).powi(2) + k * k)
            })
        }
        _ => albedo.map(|ch| srgb_to_linear(f32::from(ch) / 255.0)),
    };
    let emission = if a == 255 { 0.0 } else { f32::from(a) / 254.0 };
    let subsurface = f32::from(b.saturating_sub(65)) / 190.0;
    let pack = |v: f32| (v.clamp(0., 1.) * 255.0).round() as u8;
    [
        [
            pack(alpha),
            if g < 230 { 0 } else { 255 },
            pack(emission),
            pack(subsurface),
        ],
        [pack(f0[0]), pack(f0[1]), pack(f0[2]), pack(transmission)],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_reserved_emission_and_uses_linear_albedo_for_custom_metals() {
        let [surface, optics] = decode([255, 238, 255, 255], [128, 255, 0], 0.5);
        assert_eq!(surface, [0, 255, 0, 255]);
        assert_eq!(optics, [55, 255, 0, 128]);
        assert_eq!(decode([0, 10, 64, 254], [0; 3], 0.)[0], [255, 0, 255, 0]);
    }
}
