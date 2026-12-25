import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';

import 'package:noat/src/benchmark/benchmark_models.dart';
import 'package:noat/src/benchmark/seeded_strokes.dart';
import 'package:noat/src/benchmark/statistics.dart';

void main() {
  group('Statistics', () {
    test('mean of empty list is 0', () {
      expect(Statistics.mean(<double>[]), 0.0);
    });

    test('mean of single value', () {
      expect(Statistics.mean([5.0]), 5.0);
    });

    test('mean of multiple values', () {
      expect(Statistics.mean([1.0, 2.0, 3.0, 4.0, 5.0]), 3.0);
    });

    test('median of odd count', () {
      expect(Statistics.median([1.0, 2.0, 3.0]), 2.0);
    });

    test('median of even count', () {
      expect(Statistics.median([1.0, 2.0, 3.0, 4.0]), 2.5);
    });

    test('median of empty list is 0', () {
      expect(Statistics.median(<double>[]), 0.0);
    });

    test('p90 of single value', () {
      expect(Statistics.p90([42.0]), 42.0);
    });

    test('p90 of sorted values', () {
      final values = List<double>.generate(100, (i) => i.toDouble());
      expect(Statistics.p90(values), 89.0);
    });

    test('p99 of sorted values', () {
      final values = List<double>.generate(100, (i) => i.toDouble());
      expect(Statistics.p99(values), 98.0);
    });

    test('max of empty list is 0', () {
      expect(Statistics.max(<double>[]), 0.0);
    });

    test('max of multiple values', () {
      expect(Statistics.max([1.0, 5.0, 3.0]), 5.0);
    });
  });

  group('SeededStrokes', () {
    test('same seed produces identical output', () {
      final a = SeededStrokes(42);
      final b = SeededStrokes(42);
      final sa = a.stroke(
        pointCount: 50,
        origin: const Offset(10, 10),
        stepX: 2.0,
        jitterY: 5.0,
      );
      final sb = b.stroke(
        pointCount: 50,
        origin: const Offset(10, 10),
        stepX: 2.0,
        jitterY: 5.0,
      );
      expect(sa, sb);
    });

    test('different seeds produce different output', () {
      final a = SeededStrokes(1);
      final b = SeededStrokes(2);
      final sa = a.stroke(
        pointCount: 50,
        origin: const Offset(10, 10),
        stepX: 2.0,
        jitterY: 5.0,
      );
      final sb = b.stroke(
        pointCount: 50,
        origin: const Offset(10, 10),
        stepX: 2.0,
        jitterY: 5.0,
      );
      expect(sa, isNot(sb));
    });

    test('reseed restarts sequence', () {
      final gen = SeededStrokes(42);
      final first = gen.stroke(
        pointCount: 10,
        origin: const Offset(0, 0),
        stepX: 1.0,
        jitterY: 1.0,
      );
      gen.reseed(42);
      final second = gen.stroke(
        pointCount: 10,
        origin: const Offset(0, 0),
        stepX: 1.0,
        jitterY: 1.0,
      );
      expect(first, second);
    });

    test('longStroke produces expected point count', () {
      final gen = SeededStrokes(42);
      final points = gen.longStroke(
        pointCount: 5000,
        origin: const Offset(0, 0),
        stepX: 0.5,
      );
      expect(points.length, 5000);
    });

    test('manyStrokes produces expected count', () {
      final gen = SeededStrokes(42);
      final strokes = gen.manyStrokes(
        count: 100,
        pointsPerStroke: 10,
        origin: const Offset(0, 0),
      );
      expect(strokes.length, 100);
      expect(strokes.every((s) => s.points.length == 10), isTrue);
    });
  });

  group('BenchmarkResult JSON round trip', () {
    test('round-trips through JSON with all fields', () {
      final result = BenchmarkResult(
        appVersion: '1.1.0',
        buildNumber: '1',
        gitCommit: 'abc123',
        deviceModel: 'Pixel 7',
        androidVersion: '13',
        refreshRateHz: 90.0,
        openglesEnabled: false,
        gpuBackend: 'impeller',
        perfHudEnabled: true,
        scenarios: [
          ScenarioResult(
            name: 'Test scenario',
            index: 0,
            buildMs: [1.0, 2.0, 3.0],
            rasterMs: [2.0, 3.0, 4.0],
            frameMs: [3.0, 5.0, 7.0],
            budgetMs: 16.7,
            refreshRateHz: 90.0,
            strokeEndHitchMs: 8.0,
            bakeTimeMs: 50.0,
            paperBakeTimeMs: 100.0,
            inputToInkLatencyMs: 12.0,
            latencyMethod: 'test method',
            memoryBeforeBytes: 1000,
            memoryAfterBytes: 1100,
            cachedImageBytes: 200000,
            cachedImageCount: 2,
            imageCountGrew: false,
            exceptionOccurred: false,
            exceptionMessage: null,
            usedImageAfterDispose: false,
            strokeCountMatches: true,
          ),
        ],
        timeToFirstFrameMs: 200.0,
        shaderLoadTimeMs: 50.0,
        sustained: SustainedResult(
          iterations: 100,
          firstAvgMs: 10.0,
          lastAvgMs: 10.5,
          gotWorse: true,
        ),
      );

      final json = result.toJsonString();
      final roundTripped = BenchmarkResult.fromJson(
        jsonDecode(json) as Map<String, dynamic>,
      );

      expect(roundTripped.appVersion, result.appVersion);
      expect(roundTripped.buildNumber, result.buildNumber);
      expect(roundTripped.gitCommit, result.gitCommit);
      expect(roundTripped.deviceModel, result.deviceModel);
      expect(roundTripped.androidVersion, result.androidVersion);
      expect(roundTripped.refreshRateHz, result.refreshRateHz);
      expect(roundTripped.openglesEnabled, result.openglesEnabled);
      expect(roundTripped.perfHudEnabled, result.perfHudEnabled);
      expect(roundTripped.scenarios.length, 1);
      expect(roundTripped.scenarios.first.name, 'Test scenario');
      expect(roundTripped.scenarios.first.jankCount, 0);
      expect(roundTripped.scenarios.first.withinBudget, isTrue);
      expect(roundTripped.timeToFirstFrameMs, 200.0);
      expect(roundTripped.shaderLoadTimeMs, 50.0);
      expect(roundTripped.sustained, isNotNull);
      expect(roundTripped.sustained!.iterations, 100);
      expect(roundTripped.sustained!.gotWorse, isTrue);
    });

    test('round-trips with null optional fields', () {
      final result = BenchmarkResult(
        appVersion: '1.1.0',
        buildNumber: '1',
        gitCommit: null,
        deviceModel: 'unknown',
        androidVersion: 'unknown',
        refreshRateHz: 60.0,
        openglesEnabled: false,
        gpuBackend: 'impeller',
        perfHudEnabled: true,
        scenarios: [],
      );

      final json = result.toJsonString();
      final roundTripped = BenchmarkResult.fromJson(
        jsonDecode(json) as Map<String, dynamic>,
      );

      expect(roundTripped.gitCommit, isNull);
      expect(roundTripped.buildNumber, '1');
      expect(roundTripped.scenarios, isEmpty);
      expect(roundTripped.timeToFirstFrameMs, isNull);
      expect(roundTripped.shaderLoadTimeMs, isNull);
      expect(roundTripped.sustained, isNull);
      expect(roundTripped.gpuBackend, 'impeller');
    });
  });

  group('GPU backend carried in results', () {
    test('gpuBackend is a recognized backend value', () {
      for (final backend in <String>['impeller', 'opengles', 'unknown']) {
        final result = BenchmarkResult(
          appVersion: '1.0.0',
          buildNumber: '1',
          deviceModel: 'test',
          androidVersion: 'test',
          refreshRateHz: 60.0,
          openglesEnabled: backend == 'opengles',
          gpuBackend: backend,
          perfHudEnabled: false,
          scenarios: [],
        );
        expect(result.gpuBackend, backend);
        final roundTripped = BenchmarkResult.fromJson(
          jsonDecode(result.toJsonString()) as Map<String, dynamic>,
        );
        expect(roundTripped.gpuBackend, backend);
      }
    });
  });

  group('ScenarioResult computed getters', () {
    test('jank count and percent', () {
      final s = ScenarioResult(
        name: 'test',
        index: 0,
        buildMs: [1.0],
        rasterMs: [1.0],
        frameMs: [10.0, 20.0, 30.0],
        budgetMs: 16.7,
        refreshRateHz: 60.0,
        latencyMethod: 'test',
        cachedImageBytes: 0,
        cachedImageCount: 0,
        imageCountGrew: false,
        exceptionOccurred: false,
        usedImageAfterDispose: false,
        strokeCountMatches: true,
      );
      expect(s.jankCount, 2);
      expect(s.jankPercent, (2 / 3) * 100.0);
      expect(s.withinBudget, isFalse);
    });

    test('frame avg p90 p99 worst', () {
      final s = ScenarioResult(
        name: 'test',
        index: 0,
        buildMs: [1.0, 2.0],
        rasterMs: [1.0, 2.0],
        frameMs: [2.0, 4.0],
        budgetMs: 16.7,
        refreshRateHz: 60.0,
        latencyMethod: 'test',
        cachedImageBytes: 0,
        cachedImageCount: 0,
        imageCountGrew: false,
        exceptionOccurred: false,
        usedImageAfterDispose: false,
        strokeCountMatches: true,
      );
      expect(s.frameAvg, 3.0);
      expect(s.frameP90, 4.0);
      expect(s.frameP99, 4.0);
      expect(s.frameWorst, 4.0);
    });
  });
}
