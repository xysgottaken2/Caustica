package dev.comfyfluffy.caustica.rt.material;

import java.util.Optional;

import net.minecraft.resources.ResourceKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.sounds.BlockSoundSet;
import net.minecraft.world.level.block.sounds.BlockSoundSets;
import net.minecraft.world.level.block.state.BlockState;

import java.util.Set;

/**
 * Semantic profile classifier used only while resolving a compiled material ID. Physical values are
 * copied into immutable {@link RtMaterialDesc} records at resource load; terrain primitives carry IDs.
 */
public final class RtMaterials {
    private RtMaterials() {}

    public enum Profile {
        // The first four are the sprite-classifiable profiles ({@link #profile} can only return these);
        // RtMaterialRegistry's variant index depends on their ordinals (checked at its class load).
        // WATER/LAVA exist only for the dedicated fluid singleton headers.
        //
        // Roughness is LINEAR (GGX alpha), matching LabPBR's roughness = (1 - perceptualSmoothness)^2 and
        // what DLSS-RR wants in its guide. The comment after each value is the perceptual smoothness it
        // corresponds to, which is the easier number to reason about when re-tuning: alpha = (1 - s)^2.
        DEFAULT(0.81f, 0.0f),    // s = 0.10
        METAL(0.09f, 1.0f),      // s = 0.70
        GLASS(0.01f, 0.0f),      // s = 0.90
        SMOOTH(0.1225f, 0.0f),   // s = 0.65
        WATER(0.0064f, 0.0f),    // s = 0.92
        LAVA(0.49f, 0.0f);       // s = 0.30

        private final float roughness;
        private final float metalness;

        Profile(float roughness, float metalness) {
            this.roughness = roughness;
            this.metalness = metalness;
        }

        public float roughness() {
            return roughness;
        }

        public float metalness() {
            return metalness;
        }
    }

    /** Water roughness; near-smooth so DLSS-RR resolves stable reflections. */
    public static final float WATER_ROUGH = Profile.WATER.roughness();
    /** Lava: opaque emitter, moderately rough. */
    public static final float LAVA_ROUGH = Profile.LAVA.roughness();
    /** Default entity roughness (linear; s = 0.11). */
    public static final float ENTITY_ROUGH = 0.64f;

    private static final Set<Block> SMOOTH = Set.of(
            Blocks.QUARTZ_BLOCK, Blocks.SMOOTH_QUARTZ, Blocks.QUARTZ_BRICKS, Blocks.QUARTZ_PILLAR,
            Blocks.SMOOTH_STONE, Blocks.OBSIDIAN, Blocks.CRYING_OBSIDIAN,
            Blocks.POLISHED_GRANITE, Blocks.POLISHED_DIORITE, Blocks.POLISHED_ANDESITE,
            Blocks.POLISHED_DEEPSLATE, Blocks.POLISHED_BLACKSTONE,
            Blocks.PRISMARINE, Blocks.PRISMARINE_BRICKS, Blocks.DARK_PRISMARINE);

    /** Linear roughness (GGX alpha) for this block's surface. */
    public static float roughness(BlockState state) {
        return profile(state).roughness();
    }

    /** Stable, finite heuristic profile used as part of a compiled material key. */
    public static Profile profile(BlockState state) {
        if (state == null) return Profile.DEFAULT;
        // 26.4 replaced the SoundType singletons with data-driven BlockSoundSet keys.
        var sound = state.getSounds();
        if (isMetal(sound)) return Profile.METAL;
        if (BlockSoundSets.GLASS.equals(sound.orElse(null))) return Profile.GLASS;
        if (SMOOTH.contains(state.getBlock())) return Profile.SMOOTH;
        return Profile.DEFAULT;
    }

    /** Metalness (1 = conductor: F0 tinted by albedo, no diffuse; 0 = dielectric). */
    public static float metalness(BlockState state) {
        return profile(state).metalness();
    }

    private static boolean isMetal(Optional<ResourceKey<BlockSoundSet>> sound) {
        if (sound.isEmpty()) return false;
        ResourceKey<BlockSoundSet> key = sound.get();
        return key.equals(BlockSoundSets.METAL) || key.equals(BlockSoundSets.COPPER)
                || key.equals(BlockSoundSets.NETHERITE_BLOCK) || key.equals(BlockSoundSets.ANVIL)
                || key.equals(BlockSoundSets.CHAIN);
    }
}
