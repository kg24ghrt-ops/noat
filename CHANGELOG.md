# CHANGELOG

## 1.5.3 - 2026-12-26

### Fixed
- Finished ink stays where drawn: the baked image is painted scaled back to the logical page instead of 1:1 at physical resolution, so finished strokes no longer jump off to the right after a stroke ends

### Changed
- Simplified ink cache rebake logic in build() and shared the render-DPR cap between InkCache and PaperCache (no behaviour change)
- Bumped version to 1.5.3+8

## 1.5.1 - 2026-12-25

### Fixed
- Saved strokes now visible immediately after document load (ink cache rebakes on load)
- Persisted state no longer lost when clearing page or switching style during save (persist calls are queued)
- Render image size capped to prevent OOM on low-memory devices (max 2048 px render dimension)
- Perf HUD setState-after-dispose race condition fixed with disposed flag

### Changed
- Bumped version to 1.5.1+6

## 1.5.0 - 2026-12-25

### Added
- Save drawings to the device gallery/photos as a PNG image
- Paper types calibrated to realistic physical sizes (B5 176×250mm, A4 210×297mm, A5 148×210mm) with realistic line spacing
- Full page rendering at physical paper size instead of viewport size
- Pinch-to-zoom and pan navigation via InteractiveViewer (navigate mode toggle in app bar)

### Changed
- Bumped version to 1.5.0+5

## 1.4.2 - 2026-12-25

### Fixed
- Saving now targets the app documents directory via path_provider instead of Directory.current, so strokes and settings persist across restarts on Android
- Corrupt or tampered documents no longer crash load with an uncaught RangeError; load failures surface as a snackbar
- Perf HUD timing callback no longer calls setState after the widget is disposed

### Changed
- Benchmark and Perf HUD app version now read from the APP_VERSION dart-define instead of a hardcoded literal

## 1.4.1 - 2026-12-25

### Fixed
- Strokes no longer jump up after drawing: page size is now the body size (below status bar/AppBar) via LayoutBuilder, so baked ink matches the drawn area
- Long-stroke lag removed: live/finishing strokes use a single drawVertices path; ink shader only runs once at bake time, so per-frame cost no longer grows with stroke length
- Edge darkening reduced so strokes no longer look hollow; grain visible on dark slate ink

### Changed
- Benchmark scenarios run back to back with no cooldown; added optional "Run again in 2 minutes" toggle for cold vs warm comparison (pass 1/pass 2 in results JSON)
- Benchmark results stay in memory after the overlay closes; added "Last results" button and Copy/Share in the results panel bottom bar
- Perf HUD shows app version; instructions panel moved to bottom right and is dismissible; progress indicator shown while benchmarking

## 1.4.0 - 2026-12-25

### Added
- Ink is now powered by a GPU fragment shader: `InkShader` loads `shaders/ink.frag` and `InkPainter` draws live/finishing strokes through it, modulating ink color with paper-fiber noise on the GPU
- CI derives `APP_VERSION` from pubspec.yaml instead of a hardcoded constant (fixes the stale 1.1.0 in the profile build)

### Changed
- Bumped version to 1.4.0+4

## 1.3.0 - 2026-12-25

### Added
- Share benchmark results via the system share sheet
- GPU backend value carried in benchmark results (assumed from build flags)
- Unit tests for benchmark result JSON round trip

### Changed
- Benchmark run no longer includes the 3-minute sustained (heat) scenario by default; cooldown between scenarios reduced (20s -> 5s) so runs are much faster
- Bumped version to 1.3.0+3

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
