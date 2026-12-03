# Caustica for Horizon

This development branch targets Vulkan on Horizon 26.3 at `d2721c2de919d181eaaef2fe58bdc02b9e436e7a`. The original Slang and GLSL shaders, vendor shims, and Java renderer are the visual reference. This branch is a development build with no installable `.hnmod`.

The Rust backend creates the original Vulkan ray pipeline, descriptor sets, and shader binding table. The pipeline probe builds sample terrain acceleration structures, runs the original primary and indirect passes on a Vulkan device, and checks HDR radiance and geometry hits in the readback. The vendor probe resolves the original exports for DLSS, FSR, XeSS, and NRD. The terrain bridge captures Horizon's uploaded near sections and native LOD tiles. The core tests cover the shader ABI and the byte layout of the original near-to-LOD readiness mask. CI regenerates the world and ReSTIR layouts from Slang reflection and compares them with the Rust records.

## Validation

Compile `shaders/` with the pinned shader toolchain from the Horizon CI workflow.

```sh
python3 horizon-native/compile_shaders.py build/horizon-shaders
cargo test --locked --manifest-path horizon-native/core/Cargo.toml
cargo test --locked --all-targets --manifest-path horizon-native/backend/Cargo.toml
cargo run --locked --manifest-path horizon-native/backend/Cargo.toml --example pipeline_probe -- build/horizon-shaders
```

On a staged copy of the exact Horizon source, `stage_vulkan.py` applies the Vulkan device creation hook. Set `CAUSTICA_VULKAN=1` to opt into extra device features and terrain capture in that staged build. The capture bridge is applied with the pinned mixin tool as shown in the CI workflow.

## Remaining renderer integration

Horizon still needs to publish its near terrain and LOD geometry into Caustica's acceleration structures and material tables. This includes the LOD transition policy, repeated sprite UVs, untinted LabPBR materials, and mesh lifetime synchronization. The live frame graph, world inputs, entity and hand geometry, vendor dispatch, denoising, HDR, and frame presentation still need to be connected and tested against the Java renderer in matched scenes. DirectX 12 is outside this branch's scope.
