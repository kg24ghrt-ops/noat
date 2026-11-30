# NOAT Project Instructions

## Mission
Render hyper-realistic school paper using raw GPU shaders on Android. Native code is a thin harness; Vulkan GLSL shaders are the product. Not a wallpaper, not a 3D engine, not a web frontend.

Default stack: Kotlin/Java thin shell + C++20 headless Vulkan harness + Vulkan GLSL.

## Build environment (hard constraints)
- GitHub Actions is the official build environment. Do NOT compile locally.
- Do not install Android SDK, NDK, CMake, Android Studio, or Vulkan SDK locally.
- Do not run Gradle or native compilation locally. Do not use ADB.
- CI compiles; the phone runs the CI-built Android artifact.
- Keep temp artifacts in `$PREFIX/tmp` or `$HOME/.cache`. Never put executables in `/sdcard` (usually noexec).
- Clean temporary artifacts after tests.

## Approved native libraries only
volk, vk-bootstrap, VMA, stb_image_write, stb_image. No new dependency without asking.
Use VMA for memory (never hand-roll). Do not use Filament/bgfx/The Forge/Unity/Unreal/Godot or any custom Vulkan engine abstraction.

## Headless executable: paper-headless
- Initialize Vulkan, find Mali-G610, no surface, no swapchain, no ANativeWindow.
- One render pass, one subpass, color attachment only, no depth, no MSAA.
- Fullscreen triangle, no vertex/index buffer, loadOp DONT_CARE, storeOp STORE.
- Render into offscreen VkImage, copy to buffer, write PNG, write metrics.json.
- Optional golden diff and ASCII preview.
- CLI: `paper-headless --info` (JSON: device, vulkan_api, headless:true) and render command with `--shader --params --time --size --out --json --golden --ascii`.
- Deterministic: fixed time, fixed seed, fixed resolution, no wall-clock in golden tests.

## CI lanes
- `shader`: GLSL -> SPIR-V (glslangValidator), spirv-val, malioc (best-effort), upload SPIR-V + report.json.
- `native`: build Android arm64 headless executable (static libc++, stripped) + host Linux lavapipe smoke test, upload headless-arm64.
- `apk`: Gradle assembleDebug only.
- Wrapper: `tools/ci <lane>`, `tools/run`.

## Mali-G610 perf rules
mixed precision: highp for positional/noise/hash, mediump for lighting/color where safe. LOD-weighted noise octaves. Avoid discard/dynamic loops/dependent texture reads unless justified. Push constants for hot data, UBO for larger blocks. Fail CI on SPIR-V errors, Vulkan validation errors, golden diff above tolerance, unapproved malioc regression >10%, missing PNG/metrics.

## Git workflow
Work on feature branches. Never force-push. Never commit secrets. Inspect diffs with `git diff --check`. PRs target main. Do not claim build success until GitHub Actions confirms.

---

# Rust Migration Rules

## 1. Rust compilation for Android happens through GitHub Actions.
Rust code is compiled for Android targets (aarch64-linux-android, x86_64-linux-android)
only in CI using the NDK installed on the GitHub runner. Never run `cargo build`
for Android targets locally.

## 2. No local Gradle or Android application builds.
Do not run `./gradlew`, `gradle assembleDebug`, `assembleRelease`, or any APK/AAB
packaging locally. Android application assembly is CI-only.

## 3. No local Android NDK installation.
Do not install the Android SDK, NDK, CMake, or Android Studio locally. Use only
the host Rust toolchain for local validation.

## 4. Local validation uses Cargo formatting, checking, tests and linting only.
Permitted local commands:
- `cargo fmt --all -- --check`
- `cargo metadata --no-deps`
- `cargo check --workspace`
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`

Use isolated temporary `CARGO_HOME` and `CARGO_TARGET_DIR` to avoid polluting
shared caches on limited phone storage.

## 5. Rust modules are migrated incrementally.
Do not rewrite everything at once. For each module: inspect C++ implementation,
document behavior/API, define Rust interface, implement, add tests, compare
against C++, run Cargo validation, run CI, review regressions, then retire the
old implementation for that module.

## 6. Existing functionality must not disappear during migration.
Keep working C++ functionality intact until its Rust replacement is validated.
Do not remove existing Vulkan code, shaders, or Android lifecycle code before
the Rust replacement passes CI.

## 7. Every module must have defined interfaces and tests.
Each Rust crate must expose a public API with documentation and include unit
tests covering its responsibilities.

## 8. Cargo dependencies must be justified.
Use the smallest reasonable dependency graph. Do not add duplicate Unicode
libraries, multiple GPU abstraction layers, unnecessary serialization
frameworks, unnecessary async runtimes, or abandoned libraries.

## 9. Cargo.lock must remain committed.
Pin tested versions through the lockfile. Commit `Cargo.lock` alongside
`Cargo.toml`.

## 10. Temporary local Cargo caches and build artifacts must be cleaned after work.
Use isolated temporary directories for `CARGO_HOME` and `CARGO_TARGET_DIR`.
After validation, run `cargo clean` and remove temporary registries/caches.
Never delete `Cargo.toml`, `Cargo.lock`, Rust source files, or project config.

## 11. Never log actual user text, clipboard contents or sensitive document contents.
Logging must avoid PII and user document content.

## 12. Never claim Android runtime, GPU or physical-device verification from Cargo checks alone.
A successful `cargo check --workspace` for an Android target proves compilation,
not runtime correctness. Do not claim GPU, physical-device, or Android runtime
verification from host Cargo checks alone.

