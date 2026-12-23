# AGENTS.md

This file contains the rules every agent must follow when working on the noat project.

## VERSIONING (every pull request that changes the app MUST follow this)

The version lives in `pubspec.yaml` as `MAJOR.MINOR.PATCH+BUILD`, for example `1.1.0+1`.

- Bug, crash, runtime error or performance problem fixed: raise PATCH by 1 (1.0.0 -> 1.0.1).
- New feature, or an improvement that adds capability: raise MINOR by 1 and set PATCH to 0 (1.0.1 -> 1.1.0).
- Overhaul of a system, rewrite, or a change that breaks saved data or the old behaviour (for example a new storage format or a new rendering pipeline): raise MAJOR by 1 and set MINOR and PATCH to 0 (1.1.0 -> 2.0.0).
- Documentation, tests or CI only: no version change, but still add a CHANGELOG.md line under "Unreleased".
- If a pull request contains several kinds of change, apply the highest one.
- BUILD (the number after `+`) only ever goes up. CI sets it with `--build-number=${{ github.run_number }}`, so agents must not edit it by hand beyond keeping it higher than before.

## CHANGELOG

- Every pull request adds an entry at the top of `CHANGELOG.md`: version, date, and the sections Added, Changed, Fixed.
- One short line per item.
- Write only what is really in the pull request.

## PROJECT RULES

- Before any change: read AGENTS.md, CHANGELOG.md and pubspec.yaml.
- Never claim speed or GPU results without numbers. Say "unmeasured" if you could not measure.
- No platform-specific code in lib/. Android-only settings belong in android/.
- Benchmark and test-only code lives in `lib/src/benchmark/` and is active only with `--dart-define=PERF_HUD=true`.
- Keep `android.intent.category.LAUNCHER` (not `action.LAUNCHER`) in the manifest.
- Run `dart format .`, `flutter analyze` and `flutter test` before every pull request.
- Known limits: saving is broken on Android (`Directory.current`); CI has no real GPU, so shader looks and speed are only verified on a phone.
