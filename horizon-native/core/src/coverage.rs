// SPDX-License-Identifier: LGPL-3.0-or-later

const HEADER_WORDS: usize = 8;
const MAGIC: u32 = 0x4353_5452;
const SECTION_EDGE: i64 = 16;

/// The original Caustica any-hit shader's near/LOD handoff mask. A set bit
/// means a section is already represented in the active TLAS or known empty.
pub struct ReadyMask {
    min_block: [i64; 3],
    size: [u32; 3],
    words: Vec<u32>,
}

impl ReadyMask {
    /// `origin` is the same world-space anchor used for TLAS instances. Pass a
    /// byte limit equal to the destination GPU buffer's usable length.
    pub fn new(
        min_block: [i64; 3],
        size: [u32; 3],
        origin: [i64; 3],
        limit: usize,
    ) -> Option<Self> {
        let [width, height, depth] = size;
        let cells = width.checked_mul(height)?.checked_mul(depth)?;
        if cells == 0 {
            return None;
        }
        let word_count = cells.div_ceil(u32::BITS);
        let length = HEADER_WORDS + usize::try_from(word_count).ok()?;
        if length.checked_mul(size_of::<u32>())? > limit {
            return None;
        }
        let mut words = Vec::new();
        words.try_reserve_exact(length).ok()?;
        words.resize(length, 0);
        for axis in 0..3 {
            words[axis] = i32::try_from(min_block[axis].checked_sub(origin[axis])?).ok()? as u32;
            words[3 + axis] = size[axis];
        }
        words[6] = word_count;
        words[7] = MAGIC;
        Some(Self {
            min_block,
            size,
            words,
        })
    }

    /// `block` is the world-space minimum block of a ready section. Horizon's
    /// near section Y index is offset by the active dimension's minimum Y.
    pub fn publish(&mut self, block: [i64; 3]) {
        let [Some(x), Some(y), Some(z)] = std::array::from_fn(|axis| {
            let offset = block[axis].checked_sub(self.min_block[axis])?;
            let cell = u32::try_from(offset.div_euclid(SECTION_EDGE)).ok()?;
            (offset.rem_euclid(SECTION_EDGE) == 0 && cell < self.size[axis]).then_some(cell)
        }) else {
            return;
        };
        let bit = (y * self.size[2] + z) * self.size[0] + x;
        self.words[HEADER_WORDS + (bit / u32::BITS) as usize] |= 1 << (bit % u32::BITS);
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::near_origin;

    #[test]
    fn encodes_rebased_horizon_sections_in_original_shader_order() {
        let min = near_origin(-2, 0, -3, -64);
        let mut mask = ReadyMask::new(min, [5, 3, 4], [-20, -62, -37], 40).unwrap();
        mask.publish(near_origin(-2, 0, -3, -64)); // bit 0
        mask.publish(near_origin(2, 1, -1, -64)); // bit 34
        mask.publish(near_origin(3, 1, -1, -64)); // outside X
        mask.publish([-33, -64, -48]); // west of the window
        assert_eq!(
            mask.words(),
            &[
                (-12i32) as u32,
                (-2i32) as u32,
                (-11i32) as u32,
                5,
                3,
                4,
                2,
                0x4353_5452,
                1,
                4
            ]
        );
    }

    #[test]
    fn rejects_masks_that_cannot_fit_the_shader_or_ring_slice() {
        assert!(ReadyMask::new([0; 3], [5, 3, 4], [0; 3], 39).is_none());
        assert!(ReadyMask::new([0; 3], [u32::MAX, 2, 1], [0; 3], usize::MAX).is_none());
        assert!(ReadyMask::new([i64::MAX; 3], [1; 3], [0; 3], 36).is_none());
    }
}
