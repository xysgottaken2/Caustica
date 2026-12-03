# Caustica for Horizon

This development branch targets Vulkan on Horizon 26.3 at `d2721c2de919d181eaaef2fe58bdc02b9e436e7a`. It builds a patched Horizon client with Caustica's original Slang world passes. Horizon continues to handle controls, simulation, the HUD, and the first-person hand.

The Rust backend creates the original Vulkan ray pipeline, descriptor sets, and shader binding table. The pipeline probe builds sample terrain acceleration structures, runs the original primary and indirect passes on a Vulkan device, and checks HDR radiance and geometry hits in the readback. The vendor probe resolves the original exports for DLSS, FSR, XeSS, and NRD. The terrain bridge captures Horizon's uploaded near sections and native LOD tiles. The core tests cover the shader ABI and the byte layout of the original near-to-LOD readiness mask. CI regenerates the world and ReSTIR layouts from Slang reflection and compares them with the Rust records.

## Validation

Compile `shaders/` with the pinned shader toolchain from the Horizon CI workflow.

```sh
python3 horizon-native/compile_shaders.py build/horizon-shaders
cargo test --locked --manifest-path horizon-native/core/Cargo.toml
cargo test --locked --all-targets --manifest-path horizon-native/backend/Cargo.toml
cargo run --locked --manifest-path horizon-native/backend/Cargo.toml --example pipeline_probe -- build/horizon-shaders
```

On a copy of the exact Horizon source, set `.horizon-revision` to the pinned revision, run `stage_vulkan.py`, then apply the mixins as shown in the CI workflow. Build `horizon-client` from the resulting workspace.

## Run the Windows client

Extract the Windows client CI artifact. Point `--resources` to the prepared Horizon 26.3 resources from your own installation and `--game-dir` to your game folder. The Vulkan adapter must support the ray-tracing extensions used by the original shaders. In PowerShell, run from the artifact folder:

```powershell
$env:CAUSTICA_VULKAN = '1'
$env:CAUSTICA_SHADER_DIR = (Resolve-Path shaders).Path
& .\horizon-client.exe --resources 'C:\path\to\horizon-client\26.3' --game-dir 'C:\path\to\game'
```

The native renderer captures Horizon's near terrain, LOD tiles, and shared entity atlas. It translates the LabPBR surface maps, traces the world and indirect lighting, then composites before the HUD. `CAUSTICA_UPSCALER` selects `off`, `dlss` (Ray Reconstruction), `fsr`, or `xess`. Use `CAUSTICA_VENDOR_DIR` for the corresponding original shim and its vendor runtime. `CAUSTICA_TRACE_FRAMES=1` prints real ray frame and LOD counts for smoke testing.
