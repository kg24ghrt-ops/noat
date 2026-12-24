# CHANGELOG

## 1.2.0 - 2026-12-24

### Added
- Unit tests for the profiling helpers (spike detection, bottleneck classification, problem detection, JSON round-trips)
- Benchmark JSON now saved to the app documents directory via path_provider so it is retrievable on Android

### Changed
- Bumped version to 1.2.0+2

## 1.1.0 - 2026-12-23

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
