package dev.comfyfluffy.caustica.mixin;

import com.mojang.blaze3d.pipeline.RenderPipeline;
import net.minecraft.client.renderer.rendertype.RenderSetup;
import net.minecraft.client.renderer.rendertype.RenderType;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.gen.Accessor;

/**
 * Exposes {@link RenderType}'s private {@code state} ({@link RenderSetup}) so the RT entity-texture
 * registry can recover a per-type texture's resource Identifier (needed to locate its LabPBR
 * {@code _n}/{@code _s} sibling files). {@code prepare()} only yields image views, not locations.
 *
 * <p>Also exposes the private {@code nonOitPipeline}: 26.4 replaced {@code RenderSetup.pipeline}
 * with a per-stage provider, and {@code nonOitPipeline} is the plain (non-OIT) pipeline the entity
 * collector classifies render types by (shader defines, location, topology).
 */
@Mixin(RenderType.class)
public interface RenderTypeAccessor {
    @Accessor("state")
    RenderSetup caustica$state();

    @Accessor("nonOitPipeline")
    RenderPipeline caustica$nonOitPipeline();
}
