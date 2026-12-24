import 'package:flutter_test/flutter_test.dart';

import 'package:noat/src/benchmark/benchmark_models.dart';
import 'package:noat/src/benchmark/profiling.dart';

void main() {
  group('SpikeDetector', () {
    test('returns no spikes for an empty frame list', () {
      final spikes = SpikeDetector.detect(
        frames: <double>[],
        buildMs: <double>[],
        rasterMs: <double>[],
        budgetMs: 16.7,
      );
      expect(spikes, isEmpty);
    });

    test('returns no spikes when all frames are within budget and flat', () {
      final spikes = SpikeDetector.detect(
        frames: List<double>.filled(100, 8.0),
        buildMs: List<double>.filled(100, 4.0),
        rasterMs: List<double>.filled(100, 4.0),
        budgetMs: 16.7,
      );
      expect(spikes, isEmpty);
    });

    test('detects a frame over the refresh budget as a spike', () {
      final frames = <double>[...List<double>.filled(50, 8.0), 50.0];
      final spikes = SpikeDetector.detect(
        frames: frames,
        buildMs: List<double>.filled(frames.length, 4.0),
        rasterMs: List<double>.filled(frames.length, 4.0),
        budgetMs: 16.7,
      );
      expect(spikes, hasLength(1));
      expect(spikes.first.frameIndex, 50);
      expect(spikes.first.frameMs, 50.0);
      expect(spikes.first.overBudget, isTrue);
    });

    test(
      'detects an outlier spike below budget via MAD when variance is high',
      () {
        final frames = <double>[...List<double>.filled(40, 8.0), 25.0, 40.0];
        final spikes = SpikeDetector.detect(
          frames: frames,
          buildMs: List<double>.filled(frames.length, 4.0),
          rasterMs: List<double>.filled(frames.length, 4.0),
          budgetMs: 16.7,
        );
        expect(spikes.isNotEmpty, isTrue);
        expect(spikes.any((s) => s.frameIndex == 40), isTrue);
        expect(spikes.any((s) => s.frameIndex == 41), isTrue);
      },
    );

    test('classifies a build-dominated spike as build', () {
      final spikes = SpikeDetector.detect(
        frames: <double>[8.0, 40.0],
        buildMs: <double>[4.0, 35.0],
        rasterMs: <double>[4.0, 4.0],
        budgetMs: 16.7,
      );
      expect(spikes.last.cause, SpikeCause.build);
    });

    test('classifies a raster-dominated spike as raster', () {
      final spikes = SpikeDetector.detect(
        frames: <double>[8.0, 40.0],
        buildMs: <double>[4.0, 4.0],
        rasterMs: <double>[4.0, 35.0],
        budgetMs: 16.7,
      );
      expect(spikes.last.cause, SpikeCause.raster);
    });

    test('applies frameOffset to scenario-relative indices', () {
      final spikes = SpikeDetector.detect(
        frames: <double>[50.0],
        buildMs: <double>[45.0],
        rasterMs: <double>[4.0],
        budgetMs: 16.7,
        frameOffset: 100,
      );
      expect(spikes.first.frameIndex, 100);
    });
  });

  group('BottleneckClassifier', () {
    test('classifies build-dominated work as buildBound', () {
      expect(
        BottleneckClassifier.classify(buildAvgMs: 12.0, rasterAvgMs: 4.0),
        Bottleneck.buildBound,
      );
    });

    test('classifies raster-dominated work as rasterBound', () {
      expect(
        BottleneckClassifier.classify(buildAvgMs: 4.0, rasterAvgMs: 12.0),
        Bottleneck.rasterBound,
      );
    });

    test('classifies comparable-but-high raster as gpuBound', () {
      expect(
        BottleneckClassifier.classify(buildAvgMs: 8.0, rasterAvgMs: 10.0),
        Bottleneck.gpuBound,
      );
    });

    test('classifies low comparable work as balanced', () {
      expect(
        BottleneckClassifier.classify(buildAvgMs: 6.0, rasterAvgMs: 5.0),
        Bottleneck.balanced,
      );
    });

    test('classifies two zeros as balanced', () {
      expect(
        BottleneckClassifier.classify(buildAvgMs: 0.0, rasterAvgMs: 0.0),
        Bottleneck.balanced,
      );
    });
  });

  group('ProfileProblem', () {
    test('round-trips through JSON', () {
      final problem = ProfileProblem(
        id: 'jank-0',
        title: 'Jank in scenario 0',
        description: '20% of frames over budget.',
        severity: ProfileProblemSeverity.error,
        category: ProfileProblemCategory.jank,
        value: 20.0,
        threshold: 0.0,
        scenarioIndex: 0,
      );
      final roundTripped = ProfileProblem.fromJson(problem.toJson());
      expect(roundTripped.id, problem.id);
      expect(roundTripped.title, problem.title);
      expect(roundTripped.description, problem.description);
      expect(roundTripped.severity, problem.severity);
      expect(roundTripped.category, problem.category);
      expect(roundTripped.value, problem.value);
      expect(roundTripped.threshold, problem.threshold);
      expect(roundTripped.scenarioIndex, problem.scenarioIndex);
    });

    test('severityLabel maps each severity', () {
      expect(
        ProfileProblem(
          id: 'a',
          title: 't',
          description: 'd',
          severity: ProfileProblemSeverity.info,
          category: ProfileProblemCategory.jank,
        ).severityLabel,
        'Info',
      );
      expect(
        ProfileProblem(
          id: 'a',
          title: 't',
          description: 'd',
          severity: ProfileProblemSeverity.warning,
          category: ProfileProblemCategory.jank,
        ).severityLabel,
        'Warning',
      );
      expect(
        ProfileProblem(
          id: 'a',
          title: 't',
          description: 'd',
          severity: ProfileProblemSeverity.error,
          category: ProfileProblemCategory.jank,
        ).severityLabel,
        'Error',
      );
      expect(
        ProfileProblem(
          id: 'a',
          title: 't',
          description: 'd',
          severity: ProfileProblemSeverity.critical,
          category: ProfileProblemCategory.jank,
        ).severityLabel,
        'Critical',
      );
    });
  });

  group('FrameSpike', () {
    test('round-trips through JSON', () {
      final spike = FrameSpike(
        frameIndex: 3,
        frameMs: 40.0,
        buildMs: 35.0,
        rasterMs: 4.0,
        overBudget: true,
        cause: SpikeCause.build,
      );
      final roundTripped = FrameSpike.fromJson(spike.toJson());
      expect(roundTripped.frameIndex, spike.frameIndex);
      expect(roundTripped.frameMs, spike.frameMs);
      expect(roundTripped.buildMs, spike.buildMs);
      expect(roundTripped.rasterMs, spike.rasterMs);
      expect(roundTripped.overBudget, spike.overBudget);
      expect(roundTripped.cause, spike.cause);
    });
  });

  group('GpuShaderProfile', () {
    test('round-trips through JSON', () {
      final shader = GpuShaderProfile(
        shaderLoadTimeMs: 120.0,
        shaderCompileTimeMs: 45.0,
        firstShaderFrameMs: 165.0,
        gpuBackend: 'impeller',
        compilationSpikes: 2,
        uniformUpdateTimeMs: 3.5,
      );
      final roundTripped = GpuShaderProfile.fromJson(shader.toJson());
      expect(roundTripped.shaderLoadTimeMs, shader.shaderLoadTimeMs);
      expect(roundTripped.shaderCompileTimeMs, shader.shaderCompileTimeMs);
      expect(roundTripped.firstShaderFrameMs, shader.firstShaderFrameMs);
      expect(roundTripped.gpuBackend, shader.gpuBackend);
      expect(roundTripped.compilationSpikes, shader.compilationSpikes);
      expect(roundTripped.uniformUpdateTimeMs, shader.uniformUpdateTimeMs);
    });

    test('defaults unknown backend and zero spikes', () {
      final shader = const GpuShaderProfile();
      expect(shader.gpuBackend, 'unknown');
      expect(shader.compilationSpikes, 0);
      expect(shader.uniformUpdateTimeMs, 0.0);
    });
  });

  group('ProfileReportBuilder', () {
    ScenarioResult scenario({
      required int index,
      required String name,
      required List<double> frameMs,
      required List<double> buildMs,
      required List<double> rasterMs,
      double budgetMs = 16.7,
      bool imageCountGrew = false,
      bool exceptionOccurred = false,
      String? exceptionMessage,
      bool usedImageAfterDispose = false,
      bool strokeCountMatches = true,
    }) {
      return ScenarioResult(
        name: name,
        index: index,
        buildMs: buildMs,
        rasterMs: rasterMs,
        frameMs: frameMs,
        budgetMs: budgetMs,
        refreshRateHz: 60.0,
        latencyMethod: 'test',
        cachedImageBytes: 0,
        cachedImageCount: 0,
        imageCountGrew: imageCountGrew,
        exceptionOccurred: exceptionOccurred,
        exceptionMessage: exceptionMessage,
        usedImageAfterDispose: usedImageAfterDispose,
        strokeCountMatches: strokeCountMatches,
      );
    }

    test(
      'builds a clean report with no problems when everything is within budget',
      () {
        final scenarios = <dynamic>[
          scenario(
            index: 0,
            name: 'Scenario 0',
            frameMs: List<double>.filled(30, 8.0),
            buildMs: List<double>.filled(30, 4.0),
            rasterMs: List<double>.filled(30, 4.0),
          ),
        ];
        final report = ProfileReportBuilder(
          deviceModel: 'Pixel 7',
          androidVersion: '14',
          refreshRateHz: 90.0,
          gpuBackend: 'impeller',
          scenarios: scenarios,
          shader: const GpuShaderProfile(),
        ).build(generatedAt: '2026-12-24T20:00:00Z');

        expect(report.generatedAt, '2026-12-24T20:00:00Z');
        expect(report.deviceModel, 'Pixel 7');
        expect(report.problems, isEmpty);
        expect(report.spikes, isEmpty);
        expect(report.jankPercent, 0.0);
        expect(report.hasCriticalProblems, isFalse);
        expect(report.problemsBySeverity, isEmpty);
      },
    );

    test('detects jank as a warning/error/critical problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Janky',
          frameMs: <double>[8.0, 30.0, 30.0, 30.0],
          buildMs: <double>[4.0, 4.0, 4.0, 4.0],
          rasterMs: <double>[4.0, 4.0, 4.0, 4.0],
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final jankProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.jank)
          .toList();
      expect(jankProblems, isNotEmpty);
      expect(jankProblems.first.severity, ProfileProblemSeverity.critical);
      expect(report.hasCriticalProblems, isTrue);
      expect(report.jankPercent, 75.0);
    });

    test('detects frame spikes as a problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Spiky',
          frameMs: <double>[8.0, 8.0, 80.0, 8.0],
          buildMs: <double>[4.0, 4.0, 75.0, 4.0],
          rasterMs: <double>[4.0, 4.0, 4.0, 4.0],
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      expect(report.spikes, isNotEmpty);
      expect(report.spikes.first.frameMs, 80.0);
      final spikeProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.spike)
          .toList();
      expect(spikeProblems, isNotEmpty);
      expect(spikeProblems.first.title, contains('Frame spikes'));
    });

    test('detects memory growth as an error problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Leaky',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
          imageCountGrew: true,
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final memoryProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.memory)
          .toList();
      expect(memoryProblems, isNotEmpty);
      expect(memoryProblems.first.severity, ProfileProblemSeverity.error);
      expect(memoryProblems.first.title, contains('Image cache growth'));
    });

    test('detects an exception as a critical problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Crashy',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
          exceptionOccurred: true,
          exceptionMessage: 'boom',
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final excProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.shader)
          .toList();
      expect(excProblems, isNotEmpty);
      expect(excProblems.first.severity, ProfileProblemSeverity.critical);
      expect(excProblems.first.description, 'boom');
    });

    test('detects used-image-after-dispose as a critical memory problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'DisposeBug',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
          usedImageAfterDispose: true,
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final disposeProblems = report.problems
          .where(
            (p) =>
                p.category == ProfileProblemCategory.memory &&
                p.severity == ProfileProblemSeverity.critical,
          )
          .toList();
      expect(disposeProblems, isNotEmpty);
      expect(disposeProblems.first.title, contains('Used image after dispose'));
    });

    test('detects slow shader load as a warning problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Normal',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(shaderLoadTimeMs: 800.0),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final shaderProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.shader)
          .toList();
      expect(shaderProblems, isNotEmpty);
      expect(shaderProblems.any((p) => p.title == 'Slow shader load'), isTrue);
      expect(shaderProblems.first.severity, ProfileProblemSeverity.warning);
    });

    test('detects shader compilation spikes as a warning problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Normal',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(compilationSpikes: 3),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final spikeProblems = report.problems
          .where(
            (p) =>
                p.category == ProfileProblemCategory.shader &&
                p.title == 'Shader compilation spikes',
          )
          .toList();
      expect(spikeProblems, isNotEmpty);
      expect(spikeProblems.first.severity, ProfileProblemSeverity.warning);
    });

    test('detects sustained regression as an error problem', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Normal',
          frameMs: List<double>.filled(30, 8.0),
          buildMs: List<double>.filled(30, 4.0),
          rasterMs: List<double>.filled(30, 4.0),
        ),
      ];
      final sustained = SustainedResult(
        iterations: 100,
        firstAvgMs: 8.0,
        lastAvgMs: 12.0,
        gotWorse: true,
      );
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        sustained: sustained,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final sustainedProblems = report.problems
          .where((p) => p.category == ProfileProblemCategory.sustained)
          .toList();
      expect(sustainedProblems, isNotEmpty);
      expect(sustainedProblems.first.severity, ProfileProblemSeverity.error);
      expect(
        sustainedProblems.first.title,
        'Sustained performance regression (heat)',
      );
    });

    test(
      'classifies overall bottleneck as buildBound when build dominates',
      () {
        final scenarios = <dynamic>[
          scenario(
            index: 0,
            name: 'BuildHeavy',
            frameMs: <double>[20.0, 20.0],
            buildMs: <double>[18.0, 18.0],
            rasterMs: <double>[2.0, 2.0],
          ),
        ];
        final report = ProfileReportBuilder(
          deviceModel: 'Pixel 7',
          androidVersion: '14',
          refreshRateHz: 60.0,
          gpuBackend: 'impeller',
          scenarios: scenarios,
          shader: const GpuShaderProfile(),
        ).build(generatedAt: '2026-12-24T20:00:00Z');

        expect(report.bottleneck, Bottleneck.buildBound);
      },
    );

    test('problemsBySeverity orders most severe first', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'Mixed',
          frameMs: <double>[8.0, 80.0, 8.0],
          buildMs: <double>[4.0, 75.0, 4.0],
          rasterMs: <double>[4.0, 4.0, 4.0],
          imageCountGrew: true,
          exceptionOccurred: true,
          exceptionMessage: 'boom',
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final ordered = report.problemsBySeverity;
      expect(ordered, isNotEmpty);
      expect(ordered.first.severity, ProfileProblemSeverity.critical);
      // Severities should be non-increasing.
      for (var i = 1; i < ordered.length; i++) {
        expect(
          ordered[i - 1].severity.index,
          greaterThanOrEqualTo(ordered[i].severity.index),
        );
      }
    });

    test('round-trips through JSON', () {
      final scenarios = <dynamic>[
        scenario(
          index: 0,
          name: 'RoundTrip',
          frameMs: <double>[8.0, 30.0],
          buildMs: <double>[4.0, 25.0],
          rasterMs: <double>[4.0, 4.0],
        ),
      ];
      final report = ProfileReportBuilder(
        deviceModel: 'Pixel 7',
        androidVersion: '14',
        refreshRateHz: 60.0,
        gpuBackend: 'impeller',
        scenarios: scenarios,
        shader: const GpuShaderProfile(shaderLoadTimeMs: 100.0),
      ).build(generatedAt: '2026-12-24T20:00:00Z');

      final roundTripped = ProfileReport.fromJson(report.toJson());
      expect(roundTripped.generatedAt, report.generatedAt);
      expect(roundTripped.deviceModel, report.deviceModel);
      expect(roundTripped.androidVersion, report.androidVersion);
      expect(roundTripped.refreshRateHz, report.refreshRateHz);
      expect(roundTripped.gpuBackend, report.gpuBackend);
      expect(roundTripped.bottleneck, report.bottleneck);
      expect(roundTripped.totalFrames, report.totalFrames);
      expect(roundTripped.jankFrames, report.jankFrames);
      expect(roundTripped.jankPercent, report.jankPercent);
      expect(roundTripped.averageFrameMs, report.averageFrameMs);
      expect(roundTripped.worstFrameMs, report.worstFrameMs);
      expect(roundTripped.shader.shaderLoadTimeMs, 100.0);
      expect(roundTripped.problems.length, report.problems.length);
      expect(roundTripped.spikes.length, report.spikes.length);
    });
  });
}
