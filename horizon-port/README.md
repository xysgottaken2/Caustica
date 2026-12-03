# Caustica for Horizon — v0.1 capture prototype (unverified)

This branch preserves the Fabric 26.3 implementation and introduces a separate Rust port.
It is NOT an installable Horizon native mod yet. It traces actual captured near terrain, offline,
using wgpu hardware ray queries. No Java hooks, injection, or game assets are distributed.

Target source: https://github.com/Akshar-Tamhankar/horizon at d2721c2de919d181eaaef2fe58bdc02b9e436e7a
(MIT community mirror; original horizon-rust/horizon returned 404). Use a legitimately owned
Minecraft 26.3 installation; review community source before building it. No unofficial binaries
are required. Caustica code remains LGPL-3.0-or-later; see the repository's license files.

## Test procedure (not yet run)

1. In a running build of the pinned Horizon source, enable CPU capture and let terrain settle:
   `horizon-ctl render-capture on`
2. Capture to a local folder: `horizon-ctl render-capture ./scene`
3. With Rust 1.95+, run:
   `cargo test --manifest-path horizon-port/Cargo.toml`
4. Try the Vulkan path:
   `cargo run --release --manifest-path horizon-port/Cargo.toml -- ./scene preview.ppm vulkan`
   Windows can also probe `dx12` instead of `vulkan`. The program rejects adapters that
   do not advertise EXPERIMENTAL_RAY_QUERY; selecting a raster backend is not evidence
   of hardware ray-query availability. No silent software fallback.

The preview is 640x360, 8 samples, up to 3 surface interactions. It uses Caustica's PCG
and cosine diffuse sampling approach, GPU BLAS/TLAS and shadow rays. Vertex tint is only
a diagnostic color (Horizon bakes face shade into it); no texture atlas/PBR, emissive
materials, alpha testing, entities, water, LOD, denoising or temporal accumulation yet.
A fixed sun and sky replace the captured time of day; only nearby solid quads are traced.
This is a first engineering slice, not a claim of graphical parity or real-time FPS.

## Native integration plan

- The capture ABI originates in crates/horizon-client-render/src/gfx/capture.rs.
  Live integration should instead cache the solid/translucent SectionMesh at Renderer::upload,
  invalidate on section/column eviction and clear_sections, and avoid full scene rebuilds.
  Section coordinates use layout.min_y; mesh positions are section-local.
- The device feature selection in gfx.rs currently does not request ray queries.
  Add an opt-in capability check and experimental feature/limit negotiation before device creation;
  separately validate the custom Vulkan HDR open path and DX12 shader compiler.
- Native render hooks in gfx/native_render.rs: native_render_needs and native_world_drawn.
  Draw after the world and before hand/HUD. WorldDrawn supplies device, queue, encoder,
  camera matrices, depth, entity quads and sprite arrays, but not all terrain meshes.
  Preserve the original world renderer when unsupported or disabled.
- Port Slang SBT stages and physical device addresses to explicit bind groups plus inline
  ray queries (or separate native Vulkan/DXR paths if wgpu does not expose required features).
  Keep resource ownership on the render thread and avoid per-frame GPU readback.
- Then add texture/UV and alpha handling, dynamic geometry, emissive lights, LabPBR,
  exposure and SVGF; vendor DLSS/FSR/NRD/XeSS integrations need separate backend work.

Source references: docs/native-mods.md and docs/graphics.md in the pinned Horizon mirror,
and wgpu 30.0.1 documentation. Existing Java branches and shaders are unchanged.

## GitHub Actions

The dedicated `Horizon Rust CI` workflow builds the Rust capture prototype on Windows x64
and Linux x64, runs CPU unit tests, and uploads platform-specific executables and license files.
It starts automatically on relevant pushes to the `horizon` branch. The existing Java CI
still builds Fabric JARs and is separate. GitHub-hosted runners do not validate hardware ray tracing.
The executable requires a Horizon render capture; it is not an installable native mod.
The dependency lockfile is generated during each build until a reviewed lockfile is committed.
