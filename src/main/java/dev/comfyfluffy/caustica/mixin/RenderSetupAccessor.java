package dev.comfyfluffy.caustica.mixin;

import net.minecraft.client.renderer.rendertype.RenderSetup;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

import java.util.Map;

/**
 * Exposes {@link RenderSetup}'s package-private {@code textures} map (sampler name → texture binding).
 * The value type {@code RenderSetup.TextureBinding} is package-private, so it's returned raw and its
 * public {@code location()} accessor is invoked reflectively by the caller. Used to recover a render
 * type's {@code Sampler0} texture Identifier for LabPBR {@code _n}/{@code _s} lookup.
 *
 * <p>In 26.4 the render type's pipeline moved to {@code RenderType.nonOitPipeline}; the entity
 * collector reads it through {@link RenderTypeAccessor#caustica$nonOitPipeline()} instead.
 */
@Mixin(RenderSetup.class)
public interface RenderSetupAccessor {
    @Accessor("textures")
    Map<String, ?> caustica$textures();
}
