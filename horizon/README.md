# Caustica for Horizon

The full port of **Caustica** — a hardware-ray-traced renderer mod for Minecraft 26.3 — to
[Horizon](https://github.com/horizon-rust/horizon) (Minecraft 26.3 rewritten in Rust).

| | |
| --- | --- |
| Shader pack | [`caustica/`](caustica/) — the renderer: path-traced GI, weather sky, water, fog, bloom, DOF, tone mapping (`.hshader`) |
| Client mod | [`caustica-hmod/`](caustica-hmod/) — the procedural lightning scheduler + thunder feeding the pack (`.hmod`) |
| Port matrix | [`PORT.md`](PORT.md) — every original feature → done / coded / approximated / blocked, with evidence |
| CI | `.github/workflows/ci.yml` → job **Horizon pack check and mod build** |

> A note on the format: the mod package Horizon loads is a **`.hmod`** zip (a folder with
> `horizon-mod.toml`) — not `.hsmod`. Shader packs are folders packed by `horizon-shader` into
> `.hshader` archives.

## Install (players)

1. Build (or download from CI) the two artifacts:
   * `caustica-1.0.0.hshader` (the pack),
   * `caustica.hmod` (the client mod).
2. Shader pack → your Horizon `shaderpacks/` directory, then pick **Caustica** in
   Options → Shader Packs. The pack targets the current player build, Nightly
   2026-12-13 · `7ec3f5b` (and runs on newer Nightlies).
3. Mod → your Horizon `horizon-mods/` directory and enable it
   (`mod.caustica:true` in `horizon-mods.txt`), or drop the `.hmod` on the Mods page.

Both are optional on their own: the pack renders without the mod (no procedural lightning), and
the mod without the pack only schedules strikes (nothing renders them).

## Build (developers)

```sh
# The pack (any OS; Rust stable):
cargo install --locked --git https://github.com/horizon-rust/horizon \
  --rev 7ec3f5b46c2cd06bff377e8080bffef3e7edff19 horizon-shader-api
horizon-shader check horizon/caustica     # manifest, WGSL, options, budgets
horizon-shader pack horizon/caustica      # → caustica-1.0.0.hshader

# The mod (wasm flavor — the flavor CI can build; SDK fetched by the tool):
cargo install --locked --git https://github.com/horizon-rust/horizon \
  --rev 7ec3f5b46c2cd06bff377e8080bffef3e7edff19 cargo-horizon-mod
cd horizon/caustica-hmod
cargo horizon-mod check                   # cargo check host+wasm32 + package rules
cargo horizon-mod build --wasm            # → target/horizon-mod/caustica.hmod
```

The mod pins SDK `7ec3f5b46c2cd06bff377e8080bffef3e7edff19` (the newest Horizon build with an SDK
release) in `[package.metadata.horizon]`; `cargo horizon-mod` downloads the SDK's
`api-source`/`surface.json` from the signed releases list at build time.

## What lives where

Horizon extension points, and how Caustica maps onto them:

* **Pack stages** — `sky` (weather-aware dome, own sun/moon/star deck, cloud deck),
  `vertex` (water waves), `material` (LabPBR, POM, wetness, water, foliage SSS),
  `entity` (scene-lit entities, glow), `weather` (storm-dimmed streaks),
  `post` chain (path trace → exposure meter/adapt → temporal accumulate → à-trous denoise →
  fog/god rays → bloom pyramid → DOF → debug views → grade), `tonemap` (AgX/PBR Neutral/ACES/
  filmic/linear/psychov + gamma/sat/contrast).
* **Pack options** — 91 options on 12 settings pages, mirroring the original's
  `RtVideoOptions` sub-screens; defaults taken from `CausticaConfig.java`.
* **Mod hooks** — `client_tick_post` (scheduler + `SoundPlay::at` thunder) and `shader_params`
  (writes `frame.mods[0..1]` for the pack's flash).

Roadmap and known gaps are in [PORT.md](PORT.md).

## License

LGPL-3.0-or-later, as the original mod.
