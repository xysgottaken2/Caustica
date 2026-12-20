# Caustica → Horizon: port status

Caustica is a hardware-ray-traced Vulkan renderer mod for **Minecraft 26.3** (Fabric,
`dev.comfyfluffy.caustica`, 164 Java files). [Horizon](https://github.com/horizon-rust/horizon) is
Minecraft 26.3 rewritten in Rust with its own mod system: shader packs (`.hshader`, a folder with
`horizon-shaders.toml` + WGSL) and mods (`.hmod`, a zip with `horizon-mod.toml` — note: **`.hmod`**,
not `.hsmod`).

This port maps every Caustica feature onto Horizon's extension points. It targets the current
player build, **Nightly 2026-12-13 · `7ec3f5b`** (CI checks against that revision): API added
after it is cut, and the affected rows say so. Status values:

* **done** — works as in the original, validated (structure, defaults, or parity with reference).
* **coded** — implemented in this port and validated by `horizon-shader check` /
  `cargo horizon-mod check` in CI, but not validated on a GPU yet (CI has no GPU; visual tuning is
  pending a play test).
* **approximated** — real behavior ships, simplified vs the original (details in the row).
* **blocked** — cannot be ported to Horizon today; reason in the row.

## Where each part of Caustica went

| Caustica feature | Horizon port | Status |
| --- | --- | --- |
| RT path tracer (path tracing core, `spp`, `max_bounces`) | Pack post pass `post/trace.wgsl`: camera-ray primary trace + `max_bounces` GI with cosine bounces, blue-noise jitter, temporal accumulation | coded |
| Direct sun light + shadows | Sun shadow rays (`trace_any`) + `[shadow]` map in material/entity stages; cloud shadows from the pack's deck | coded |
| Block light NEE (`lights.*`, ReSTIR/RIS internals) | `ray_lights_near`/`ray_light` NEE in `post/trace.wgsl` (falloff²×facing, stop-short of source blocks — the `traced_lights` reference pattern), capped at the 4 nearest lights per shade so torch-heavy scenes cannot multiply shadow rays to 16. The ReSTIR/RIS estimator tuning (`restir-*`, `ris-candidates`, `light-min-fill-ratio`) has no Horizon counterpart: NEE over the light list replaces it | approximated |
| Held/dropped item lights (`lights.held-item-light`, `dynamic-intensity`) | `held_item_light` option wired through `dynamic_light_at` (material, entity, trace), but `frame.dynamic_lights` postdates the target Nightly → the helper returns 0 | approximated (cut at `7ec3f5b`) |
| Dynamic intensity / block intensity scalars | Folded into the tracer's NEE gain; no separate options (internal constants) | approximated |
| Weather lighting (`composite.weather-lighting`) | `weather_lighting` option: dims sun/ambient/sky/streaks by `frame.rain`+`frame.thunder` (`common.wgsl`) | coded |
| Subsurface scattering (`composite.subsurface-scattering`) | `sss` option: HG forward-scatter on foliage `[[tags]]` in material + tracer | coded |
| Clouds: style, height, coverage, thickness, opacity, shadow, rain response | `[sky] clouds=false` + own deck: `clouds`, `cloud_style`, `cloud_height`, `cloud_coverage`, `cloud_thickness`, `cloud_opacity`, `cloud_shadow_strength`, `rain_cloud_response`, `rain_cloud_density`; deck also feeds cloud shadows in the tracer | coded |
| Sun/moon disks, angular radii, noon south tilt, starfield | `[sky] sun/moon/stars=false` + own disks: `sun_radius`, `moon_radius`, `sun_noon_tilt` (cosmetic tilt), phase-shaded moon, rain-hidden stars | coded |
| Water waves | wave normals in material + tracer: `water_waves`, `water_wave_strength`, `water_wave_speed`, `water_wave_detail`. The `[vertex]` geometry stage was dropped for stability — no official Horizon pack ships it — so the surface no longer moves as geometry | partial (normals only) |
| Water opacity, reflection/refraction | Fresnel split in the tracer; refraction through `opaque_color`/`opaque_depth` in the material stage; `water_opacity` | coded |
| Rain ripples (water + ground), rain refraction | `water_rain_ripples`, `water_ripple_scale/strength`, `ground_rain_ripples`, `ground_ripple_strength` (normal perturbation), `rain_refraction(_strength)` (droplet lens in `post/grade.wgsl`) | coded |
| Underwater haze / blue tint / sky | `underwater_haze(_strength)`, `underwater_blue_tint`, `underwater_sky(_distance)` in `post/fog.wgsl` + water absorption in material/tracer | coded |
| Parallax occlusion mapping | material-stage height march: `parallax*` options (the march runs to `parallax_distance`). The `[displacement]` geometry stage was dropped for stability — no official Horizon pack ships it | partial (march only) |
| Wetness (drying/gloss state) | `frame.wetness` (engine-smoothed) + `wetness*` options: gloss, darkening, transition distance | coded |
| LabPBR materials, metallic-shininess, torch emission JSONs | `block_normal_map`/`block_specular_map`, plain `set_surface`; `metallic_shininess` option; emission from LabPBR alpha + block `emission` (the three torch material JSONs map onto vanilla's own light levels — see below). The packed `set_surface_material`/`set_surface_albedo` writes and the post albedo target postdate the target Nightly → cut | coded (packed surface cut at `7ec3f5b`) |
| Entities ray-traced (BVH), entity glow, block outline, name tags | `[entity]` stage (`entities` option gates `RAY_ENTITY` in the mask; `entities_glow` maps full-bright emissive layers). Block outline re-rendering and name-tag HDR redraw are Horizon-owned draws the pack cannot intercept → outline stays Horizon's (`overlay.block-outline` has no pack hook) | approximated / blocked (outline, name tags) |
| First-person hand traced (`hand.*`) | `[entity]` kind 3 lit with the traced lighting when `hand_traced` on; hand geometry stays outside the ray scene (Horizon draws it after the post chain — no hook to move it) | approximated |
| Fog + god rays (`composite.fog*`) | `post/fog.wgsl`: HG-scattered march with sun-visibility steps, height falloff, vanilla fog tint: `fog*` options | coded |
| Volumetric-style cloud lighting (volumetric style) | `cloud_style=volumetric`: softer fbm + self-shading — an approximation of the original's ray-marched volumes (no march in the sky stage; kept cheap) | approximated |
| Lightning scheduler + thunder + flash (`rt/RtLightning`, `composite.lightning-*`) | **Mod side** (`horizon/caustica-hmod`): exponential inter-arrival, rain-gated surface strikes in 20–54 blocks, double-flash envelope, positional thunder (`minecraft:entity.lightning_bolt.thunder`); bridge via `shader_params` → `frame.mods`; pack draws the flash (point light + sky glow + halo). Settings: the original `caustica.toml` `composite.lightning-*` keys currently use their defaults as mod constants (see Gaps) | coded |
| Auto exposure (`exposure.*`) + manual EV | Kept metering/adaptation: `post/meter.wgsl` (16 stripes), `post/adapt.wgsl`, applied in `post/grade.wgsl`: `exposure_mode`, `manual_ev`, `exposure_key`, `min/max_ev`, `adapt_up/down`, `exposure_bias` | coded |
| Tone mapping operators (AgX, PBR Neutral, ACES, filmic, linear, psychov) + gamma/sat/contrast | `[tonemap] tonemap.wgsl` — same operator list and order: `tonemap_operator`, `gamma`, `saturation`, `contrast` (curves are faithful re-implementations, not bit-identical to the original's Slang) | coded |
| Bloom (quality tiers, threshold/soft-knee/radius/…) | 3-pass pyramid (`bloom_prefilter/downsample/upsample`): `bloom*` options incl. `bloom_quality` tiers | coded |
| Depth of field (`dof.*`) | `post/dof.wgsl`: thin-lens CoC + disc blur: `dof*` options incl. `focus_mode` auto/manual | coded |
| SHaRC radiance cache (`sharc.*`) | Tracer-side approximation: after `sharc_start_bounce` the tail reads a cell-quantized ambient cache (`sharc*` options all wired). True SHaRC (3-D voxel cache) needs persistent 3-D storage Horizon's kept resources don't provide; `sharc.cache-entries` and the `sharc.debug` console log have no pack-side form | approximated |
| Denoisers: DLSS RR / NRD / SVGF (`denoise.*`, `nrd.*`, `svgf_*`) | Own temporal denoiser: `accumulate.wgsl` (reprojection with jitter + depth rejection) + `denoise.wgsl` (a-trous): `denoiser` option. The a-trous albedo guide needs the post albedo target (newer Nightly) → normal/depth/luminance weights only. DLSS RR and NRD are vendor SDKs — not portable | approximated (SVGF-like) / blocked (DLSS RR, NRD) |
| Upscalers: DLSS/FSR/XeSS, frame generation, Reflex, OMM | **Blocked**: proprietary SDK integrations and engine internals (occlusion culling, presentation, low-latency) have no Horizon hooks. Horizon's own upscaler runs only when the pack has no post chain of its own | blocked |
| Debug views 0–13 (normals, albedo, depth, roughness, motion, specular, emission, SVGF stats, SHaRC) | `post/debug.wgsl`, `debug_view` option — same numbering; SVGF statistics views show the pack's own guides (approximate), view 13 paints the pack's cache cells; views 2/6/8/9 need the packed surface/albedo targets (newer Nightly) and read black at `7ec3f5b` | coded / approximated (10–12, black 2/6/8/9) |
| Settings UI (RtVideoOptions + 22 sub-screens) | Pack `[[pages]]` — one page per original sub-screen group (main, lighting, sky, water, materials, fog, exposure, tonemap, bloom, dof, sharc, debug), all 91 ported options | done |
| `config/caustica.toml` precedence (`-D` > toml > default) | Pack options persist through Horizon's shader-pack settings; the mod's lightning settings are constants today (config-file hook exists: `register_configs`) | done (pack) / approximated (mod settings) |
| Material JSONs: torches (`emission 3.0`) | Vanilla light levels + LabPBR specular alpha already carry emissive texels; no `[[materials]]` override needed (torch ids reserved via `[[tags]]` for foliage only) | approximated |
| `rt/` camera jitter + temporal accumulation | `[frame] jitter=true` (Halton 8) + `accumulate.wgsl` reprojection using `frame.jitter`/`previous_jitter` | coded |
| Distant Horizons, particles as traced billboards, weather particles as geometry, `particles.*`, `entities.max-*` streaming knobs, `terrain.*` scheduling knobs, `frame-stats` CSV profiler, heavy crash diagnostics, `RtUiOverlay` HDR UI pipeline | **Blocked**: Horizon owns chunk streaming, particle systems and UI compositing; no pack/mod hooks exist for these engine internals (the port runs within Horizon's budgets instead) | blocked |
| Vendor material overrides (`caustica/materials/*.json` non-torch) | Pack `[[materials]]` (up to 1024 sprite→id entries) can carry them; the shipped torch JSONs aren't needed (above) | done (mechanism) |

## Evidence

* **Structural validation (local):** every `[[options]]` id has a matching WGSL `override`, every
  option appears on exactly one `[[pages]]` page, all referenced files exist, 12 post passes
  (≤ 40), budget 12 ms (≤ 16), manifest parses under `tomllib`.
* **CI (authoritative):** the `horizon` job runs
  `horizon-shader check horizon/caustica` (naga parse, stage signatures, override↔option rules,
  targets, SPIR-V/HLSL/MSL at default/min/max) and `cargo horizon-mod check` +
  `build --wasm` against SDK `7ec3f5b46c2cd06bff377e8080bffef3e7edff19`
  (the newest build with an SDK release; `mixins` pin `4b21053b491513f3991272cca1898e39889de06c`
  is what `cargo horizon-mod new` writes for native flavor — unused here because the shipped mod
  is wasm-flavored, which is the flavor CI can actually build).
* **Not yet validated:** GPU rendering behavior (CI has no GPU) — a play test on
  Horizon with the packed `caustica` pack and `caustica.hmod` is the remaining gate for
  visual parity.

## Gaps and future work

1. **Mod settings/config file:** wire `register_configs`/`config_loading` so
   `composite.lightning-*` (strikes/minute, intensity, sound on/off, volume) are configurable
   from `config/caustica.toml` as in the original; today they are the original's defaults.
2. **Rainless-column strike rejection:** the original checks `isRainingAt` per sampled column
   (server read); the mod gates on the camera's rain level and unloaded columns only.
3. **True SHaRC / ReSTIR / SVGF:** would need world-sized persistent 3-D caches and iterative
   estimators beyond Horizon's kept-resource model (16 kept textures, 40 passes).
4. **Upscaler stack (DLSS/FSR/XeSS/FG/Reflex/NRD/OMM):** permanently engine-side; revisit if
   Horizon grows upscaler hooks.
5. **Tuning pass:** bloom/exposure/fog/DOF constants are ported from the original's defaults but
   need visual A/B against the Fabric build.
