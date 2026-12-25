# CHANGELOG

## 1.4.0 - 2026-12-25

### Added
- Ink is now powered by a GPU fragment shader: `InkShader` loads `shaders/ink.frag` and `InkPainter` draws live/finishing strokes through it, modulating ink color with paper-fiber noise on the GPU
- CI derives `APP_VERSION` from pubspec.yaml instead of a hardcoded constant (fixes the stale 1.1.0 in the profile build)

### Changed
- Bumped version to 1.4.0+4

## 1.3.0 - 2026-12-25

### Added
- Ink now renders with a diffuser (soft glow) via [InkPainter.diffuserSigma]
- Share benchmark results (version, backend, spikes, problems) via the system share sheet
- Benchmark result carries the GPU backend actually in use (gpuBackend)
- Unit tests for the GPU backend value and the ink diffuser repaint trigger

### Changed
- Benchmark run no longer includes the 3-minute sustained (heat) scenario by default; cooldown between scenarios reduced (20s -> 5s) so runs are much faster
- GPU backend reported from the OPENGLES dart-define instead of a hardcoded constant
- Bumped version to 1.3.0+3

## 1.2.0 - 2026-12-24

### Added
- Perf HUD with frame timing collection and benchmark button (PERF_HUD only)
- Full benchmark mode with 10 scenarios, results table, compare view, save look
- GPU-powered live stroke rendering via drawVertices
- Paper shader output cached to an image
- Finished ink cached as a single image
- Reduced per-pointer-move work and deferred JSON encoding
- AGENTS.md project instruction file
- CI build numbers via --build-number=${{ github.run_number }}
- Version name and build number on benchmark screen and results JSON

### Fixed
- Sawtooth/zipper pattern on steep diagonal strokes
- Ink flicker when a stroke ends

## 1.0.0 - 2026-12-23

### Added
- Modular NOAT MVP with GPU-powered paper rendering and handwriting
- Finished ink cached as a single image
- Paper shader output cached to an image
- Reduced per-pointer-move work and deferred JSON encoding
- Signed release APK build using repository secrets
- Flutter Android CI workflow

### Fixed
- Launcher category typo (action.LAUNCHER -> category.LAUNCHER)
- Analyzer lints, shader safety, Android memory settings, and CI test step
