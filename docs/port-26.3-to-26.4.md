# Porting Caustica from Minecraft 26.3 to 26.4

26.4 is an API-breaking release: it cannot consume the 26.3 Mixin set or the 26.3 ABI contract.
This document records what the port changed, what the compiler and CI found, and what remains
unproven. The previous port is documented in [`port-26.2-to-26.3.md`](port-26.2-to-26.3.md).

## Toolchain

| Component | 26.3 | 26.4 |
|---|---|---|
| Minecraft | 26.3 | **26.4** |
| Fabric Loader | 0.19.5 | **0.20.1** |
| Fabric API | 0.161.0+26.3 | **0.170.0+26.4.1** |
| Loom | 1.18.2 | **1.19.7** |
| Gradle wrapper | (pinned) | **9.8.0**, distribution sha256 `bafd5ce9cfaea0fbccfdc8439a1ac42fbd4cd9c89dc9a988228d8a2639a58e6c` |
| Java | 25 | 25 |

Loom versions below 1.19 fail to parse the 26.4 LWJGL `3.4.3-mojang` artifacts, which is why the
wrapper moves with Loom. Everything else (no-remap marker plugin, `clientOnlyMinecraftJar()`,
shader toolchain, pinned action SHAs) is unchanged.

## The 26.3 → 26.4 break, and how each item is handled

| 26.3 | 26.4 | Handling |
|---|---|---|
| `VulkanInstance(String, int, int)` | `VulkanInstance(String, int, int, boolean, boolean)` | Hook re-targeted; ABI row updated |
| `LevelRenderer.render(…, CameraRenderState, …)` (4-arg) | 5-arg with `GpuBufferSlice` before the trailing `boolean` | `LevelRendererMixin` re-targeted |
| `ChunkSectionLayer.vertexFormat` field | removed; `pipeline(...)` gains `(ZZZZ, OitStage, Z)` and owns the format | Field row dropped; new method row added |
| `RenderPipeline.getVertexFormatBinding()` / `isCull()` | moved onto `RenderPipeline` returning `com.mojang.blaze3d.vertex.VertexFormat` (the `renderpearl.api.vertex.VertexFormat` type is gone) | ABI rows re-owned; `StagedVertexBuffer$Draw.format` descriptor updated to the blaze3d type |
| `RenderPipelines.CUTOUT_TERRAIN` / `TRANSLUCENT_TERRAIN(_MULTIDRAW)` fields | replaced by `RenderPipelines.terrain(TerrainParameters)` | Field rows dropped; method row added |
| `PreparedRenderType.draw(ExecuteInfo, RenderPass)` | third parameter `RenderPipeline` added | ABI row updated |
| `VulkanBackend.createDevice(String, int)` (private) | public `(String, int, GpuDebugOptions)` overload is the hook target | ABI row updated |
| `GpuDebugOptions` (4 comps) | 6-component record | Never constructed by the mod; noted only |
| `AbstractTexture.getTextureView()` | `TextureHandle.textureView()` | `RtEntityTextures`, `RtComposite` re-targeted; vanilla atlas views go through `textureManager.getTexture(…).textureView()` |
| `BlockBehaviour.getSounds()` → `SoundType` | `Optional<ResourceKey<BlockSoundSet>>`; `SoundType` replaced by `BlockSoundSets` | `RtMaterials` profiles compare keys with `equals` (Optional has no `contains`) |
| `FluidRenderer.Output.getBuilder(ChunkSectionLayer)` | `put(ChunkSectionLayer, x, y, z, BakedQuad, tint, brightness, light)` | The RT fluid path keeps vertex streaming, so `RtFluidMesher` owns the `Output` contract and `FluidCapture` implements that instead of vanilla's interface |
| FRAPI `FabricOrderedSubmitNodeCollector.submitItem(…, MeshView, …)` | `(…, Mesh, …)` (Mesh extends MeshView) | `RtEntityCollector` override updated |
| `createRenderPass(...)` overloads | all gain a `RenderPassLayout` second parameter (`RenderPassLayouts.COLOR_ONLY`, `COLOR_DEPTH`, …) | `GameRendererMixin` routes through the varargs-compatible overload with `@ModifyArgs` |
| `Mth.clamp(...)` | removed (JDK `Math.clamp` covers float/int) | Mechanical replacement |
| White/external texture registration | `TextureResources.from2dImage(Supplier, NativeImage)` + `registerProvider(Identifier, ExternalTextureProvider)` | `RtUiOverlay` re-targeted |

## The ABI contract

`docs/minecraft-26.3-abi.tsv` is renamed to `docs/minecraft-26.4-abi.tsv` and retargeted: **163
member signatures**, all resolving against the 26.4 tree (`mc-dataminning` tag `26.4` — the same
decompilation the previous port used). Rows changed only where the table above says so; rows whose
members no longer exist (the four terrain-pipeline fields, `ChunkSectionLayer.vertexFormat`) were
removed rather than repaired, and the three hook contracts (`TerrainHookContract`,
`EntityHookContract`, mixin registration) were re-derived from 26.4 bytecode without logic changes.

## Breakage that only the compiler could find

Static cross-checking resolved types and descriptors, but the first CI compile still failed on four
things, all fixed:

- `FluidCapture` implemented `FluidRenderer.Output`, which no longer has `getBuilder` (see table).
- The FRAPI `submitItem` override passed `MeshView` where 26.4 injects `Mesh`.
- `RtMaterials` called `Optional.contains(...)` — Java's Optional never had it; key comparisons
  now use `equals`.
- `RtViewmodelRayTracingTest` pinned the ABI contract by its old `26.3` filename.

The Windows shims job also failed at `Setup Vulkan SDK` (exit 127): `setup-vulkan-sdk`'s
prerequisite step runs `unzip`, which recent Windows runner images no longer ship. The workflow
installs it via `choco` first — the same fix the Horizon branch had already proven.

## CI evidence

Run [`50511576674`](https://github.com/xysgottaken2/Caustica/actions/runs/50511576674) (commit
`6d9764e`) is green on all four jobs:

- *JVM, ABI and JAR checks (no GPU)* — buildSrc contract tests, `compileJava` against 26.4, the
  renderer unit-test suite (183 tests), `verifyMinecraftAbi` (163 member signatures),
  `jar verifyModJar`.
- *Build Windows shims (NGX, FSR, NRD, XeSS)* and *Build Linux NGX shim* — the shim libraries.
- *Build bundled mod JAR* — rebuilds the JAR with those artifacts and asserts every requested
  native is present (`caustica-bundled-jar` artifact).

## What CI does not prove

Runtime applicability of any Mixin, whether a hook is reached at the right moment, GPU/SPIR-V
behaviour at dispatch time, vendor SDK interaction (DLSS/FSR/XeSS/NRD), the reflection-based
`DistantHorizonsCompat` texture-view lookup (its target class is DH's own, not Minecraft's), and
anything visual. Those require a Vulkan ray-tracing GPU and a real client session.
