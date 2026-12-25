import 'dart:convert';

import 'profiling.dart';
import 'statistics.dart';

/// The result of a single benchmark scenario.
class ScenarioResult {
  /// Scenario name (e.g. "Empty page, 200-point stroke").
  final String name;

  /// Scenario index (0-based) for ordering.
  final int index;

  /// Frame build times in ms.
  final List<double> buildMs;

  /// Frame raster times in ms.
  final List<double> rasterMs;

  /// Total frame times (build + raster) in ms.
  final List<double> frameMs;

  /// Refresh budget in ms (8.3 at 120 Hz, 16.7 at 60 Hz).
  final double budgetMs;

  /// Detected display refresh rate in Hz.
  final double refreshRateHz;

  /// Stroke-end hitch: worst frame within 300 ms after a stroke ended (ms).
  final double? strokeEndHitchMs;

  /// Bake time for the measured stroke (ms).
  final double? bakeTimeMs;

  /// Paper bake time (ms).
  final double? paperBakeTimeMs;

  /// Input-to-ink latency (ms), or null if not measurable.
  final double? inputToInkLatencyMs;

  /// How input-to-ink latency is measured (human-readable).
  final String latencyMethod;

  /// Process RSS before the scenario (bytes).
  final int? memoryBeforeBytes;

  /// Process RSS after the scenario (bytes).
  final int? memoryAfterBytes;

  /// Total bytes of cached images alive after the scenario.
  final int cachedImageBytes;

  /// Number of ui.Image objects alive after the scenario.
  final int cachedImageCount;

  /// Whether the ui.Image count grew on each repeat (leak check).
  final bool imageCountGrew;

  /// Whether any exception occurred during the scenario.
  final bool exceptionOccurred;

  /// Exception message, if any.
  final String? exceptionMessage;

  /// Whether a cached image was used after dispose.
  final bool usedImageAfterDispose;

  /// Whether stroke count matches strokes drawn.
  final bool strokeCountMatches;

  ScenarioResult({
    required this.name,
    required this.index,
    required this.buildMs,
    required this.rasterMs,
    required this.frameMs,
    required this.budgetMs,
    required this.refreshRateHz,
    this.strokeEndHitchMs,
    this.bakeTimeMs,
    this.paperBakeTimeMs,
    this.inputToInkLatencyMs,
    required this.latencyMethod,
    this.memoryBeforeBytes,
    this.memoryAfterBytes,
    required this.cachedImageBytes,
    required this.cachedImageCount,
    required this.imageCountGrew,
    required this.exceptionOccurred,
    this.exceptionMessage,
    required this.usedImageAfterDispose,
    required this.strokeCountMatches,
  });

  /// Average frame build time (ms).
  double get buildAvg => Statistics.mean(buildMs);

  /// Average frame raster time (ms).
  double get rasterAvg => Statistics.mean(rasterMs);

  /// Average total frame time (ms).
  double get frameAvg => Statistics.mean(frameMs);

  /// 90th percentile total frame time (ms).
  double get frameP90 => Statistics.p90(frameMs);

  /// 99th percentile total frame time (ms).
  double get frameP99 => Statistics.p99(frameMs);

  /// Worst total frame time (ms).
  double get frameWorst => Statistics.max(frameMs);

  /// Count of frames over the refresh budget.
  int get jankCount => frameMs.where((f) => f > budgetMs).length;

  /// Percentage of frames over the refresh budget.
  double get jankPercent =>
      frameMs.isEmpty ? 0.0 : (jankCount / frameMs.length) * 100.0;

  /// Whether the scenario passed its budget (jank percent == 0).
  bool get withinBudget => jankCount == 0;

  Map<String, dynamic> toJson() => <String, dynamic>{
    'name': name,
    'index': index,
    'build_avg_ms': buildAvg,
    'raster_avg_ms': rasterAvg,
    'frame_avg_ms': frameAvg,
    'frame_p90_ms': frameP90,
    'frame_p99_ms': frameP99,
    'frame_worst_ms': frameWorst,
    'budget_ms': budgetMs,
    'refresh_rate_hz': refreshRateHz,
    'jank_count': jankCount,
    'jank_percent': jankPercent,
    'within_budget': withinBudget,
    'stroke_end_hitch_ms': strokeEndHitchMs,
    'bake_time_ms': bakeTimeMs,
    'paper_bake_time_ms': paperBakeTimeMs,
    'input_to_ink_latency_ms': inputToInkLatencyMs,
    'latency_method': latencyMethod,
    'memory_before_bytes': memoryBeforeBytes,
    'memory_after_bytes': memoryAfterBytes,
    'cached_image_bytes': cachedImageBytes,
    'cached_image_count': cachedImageCount,
    'image_count_grew': imageCountGrew,
    'exception_occurred': exceptionOccurred,
    'exception_message': exceptionMessage,
    'used_image_after_dispose': usedImageAfterDispose,
    'stroke_count_matches': strokeCountMatches,
  };

  factory ScenarioResult.fromJson(Map<String, dynamic> json) => ScenarioResult(
    name: json['name'] as String,
    index: json['index'] as int,
    buildMs: _dblList(json['build_ms']),
    rasterMs: _dblList(json['raster_ms']),
    frameMs: _dblList(json['frame_ms']),
    budgetMs: (json['budget_ms'] as num).toDouble(),
    refreshRateHz: (json['refresh_rate_hz'] as num).toDouble(),
    strokeEndHitchMs: _optDouble(json['stroke_end_hitch_ms']),
    bakeTimeMs: _optDouble(json['bake_time_ms']),
    paperBakeTimeMs: _optDouble(json['paper_bake_time_ms']),
    inputToInkLatencyMs: _optDouble(json['input_to_ink_latency_ms']),
    latencyMethod: json['latency_method'] as String? ?? '',
    memoryBeforeBytes: _optInt(json['memory_before_bytes']),
    memoryAfterBytes: _optInt(json['memory_after_bytes']),
    cachedImageBytes: (json['cached_image_bytes'] as num?)?.toInt() ?? 0,
    cachedImageCount: (json['cached_image_count'] as num?)?.toInt() ?? 0,
    imageCountGrew: json['image_count_grew'] as bool? ?? false,
    exceptionOccurred: json['exception_occurred'] as bool? ?? false,
    exceptionMessage: json['exception_message'] as String?,
    usedImageAfterDispose: json['used_image_after_dispose'] as bool? ?? false,
    strokeCountMatches: json['stroke_count_matches'] as bool? ?? false,
  );
}

/// The complete benchmark run result.
class BenchmarkResult {
  /// App version (from pubspec / dart-define).
  final String appVersion;

  /// Build number (from dart-define passed by CI via --build-number).
  final String buildNumber;

  /// Git commit (from dart-define passed by CI).
  final String? gitCommit;

  /// Device model.
  final String deviceModel;

  /// Android version (API level / release).
  final String androidVersion;

  /// Display refresh rate in Hz.
  final double refreshRateHz;

  /// Whether the OpenGLES backend flag is set.
  final bool openglesEnabled;

  /// The GPU rendering backend, assumed from [openglesEnabled] rather than
  /// detected from the running engine (not directly readable from Dart). Carried
  /// explicitly so the result and its JSON record the backend rather than a
  /// bare flag.
  final String gpuBackend;

  /// PERF_HUD flag state.
  final bool perfHudEnabled;

  /// Scenario results, in run order (the most recent pass).
  final List<ScenarioResult> scenarios;

  /// Scenario results from pass 1 (cold run), or null if only one pass ran.
  final List<ScenarioResult>? scenariosPass1;

  /// Scenario results from pass 2 (warm run after a 2-minute wait), or null if
  /// the repeat toggle was off or the second pass hasn't run yet.
  final List<ScenarioResult>? scenariosPass2;

  /// Cold start: time to first frame (ms), or null.
  final double? timeToFirstFrameMs;

  /// Cold start: shader load time (ms), or null.
  final double? shaderLoadTimeMs;

  /// Sustained scenario (scenario 3 repeated for 3 min) heat result.
  final SustainedResult? sustained;

  /// Aggregated profiling report (spikes, bottlenecks, problems, shader profile).
  ProfileReport? profileReport;

  BenchmarkResult({
    required this.appVersion,
    required this.buildNumber,
    this.gitCommit,
    required this.deviceModel,
    required this.androidVersion,
    required this.refreshRateHz,
    required this.openglesEnabled,
    required this.gpuBackend,
    required this.perfHudEnabled,
    required this.scenarios,
    this.scenariosPass1,
    this.scenariosPass2,
    this.timeToFirstFrameMs,
    this.shaderLoadTimeMs,
    this.sustained,
    this.profileReport,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'app_version': appVersion,
    'build_number': buildNumber,
    'git_commit': gitCommit,
    'device_model': deviceModel,
    'android_version': androidVersion,
    'refresh_rate_hz': refreshRateHz,
    'opengles_enabled': openglesEnabled,
    'gpu_backend': gpuBackend,
    'perf_hud_enabled': perfHudEnabled,
    'time_to_first_frame_ms': timeToFirstFrameMs,
    'shader_load_time_ms': shaderLoadTimeMs,
    'scenarios': scenarios.map((s) => s.toJson()).toList(),
    'scenarios_pass_1': scenariosPass1?.map((s) => s.toJson()).toList(),
    'scenarios_pass_2': scenariosPass2?.map((s) => s.toJson()).toList(),
    'sustained': sustained?.toJson(),
    'profile_report': profileReport?.toJson(),
  };

  String toJsonString() => jsonEncode(toJson());

  factory BenchmarkResult.fromJson(Map<String, dynamic> json) =>
      BenchmarkResult(
        appVersion: json['app_version'] as String? ?? 'unknown',
        buildNumber: json['build_number'] as String? ?? '0',
        gitCommit: json['git_commit'] as String?,
        deviceModel: json['device_model'] as String? ?? 'unknown',
        androidVersion: json['android_version'] as String? ?? 'unknown',
        refreshRateHz: (json['refresh_rate_hz'] as num?)?.toDouble() ?? 0.0,
        openglesEnabled: json['opengles_enabled'] as bool? ?? false,
        gpuBackend: json['gpu_backend'] as String? ?? 'unknown',
        perfHudEnabled: json['perf_hud_enabled'] as bool? ?? false,
        timeToFirstFrameMs: _optDouble(json['time_to_first_frame_ms']),
        shaderLoadTimeMs: _optDouble(json['shader_load_time_ms']),
        scenarios:
            (json['scenarios'] as List?)
                ?.cast<Map<String, dynamic>>()
                .map(ScenarioResult.fromJson)
                .toList() ??
            <ScenarioResult>[],
        scenariosPass1: (json['scenarios_pass_1'] as List?)
            ?.cast<Map<String, dynamic>>()
            .map(ScenarioResult.fromJson)
            .toList(),
        scenariosPass2: (json['scenarios_pass_2'] as List?)
            ?.cast<Map<String, dynamic>>()
            .map(ScenarioResult.fromJson)
            .toList(),
        sustained: json['sustained'] == null
            ? null
            : SustainedResult.fromJson(
                json['sustained'] as Map<String, dynamic>,
              ),
        profileReport: json['profile_report'] == null
            ? null
            : ProfileReport.fromJson(
                json['profile_report'] as Map<String, dynamic>,
              ),
      );
}

/// Result of the sustained (heat) scenario.
class SustainedResult {
  /// Number of iterations of scenario 3 run.
  final int iterations;

  /// Average frame time of the first iteration (ms).
  final double? firstAvgMs;

  /// Average frame time of the last iteration (ms).
  final double? lastAvgMs;

  /// Whether frame times got worse over time (heat).
  final bool? gotWorse;

  SustainedResult({
    required this.iterations,
    this.firstAvgMs,
    this.lastAvgMs,
    this.gotWorse,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'iterations': iterations,
    'first_avg_ms': firstAvgMs,
    'last_avg_ms': lastAvgMs,
    'got_worse': gotWorse,
  };

  factory SustainedResult.fromJson(Map<String, dynamic> json) =>
      SustainedResult(
        iterations: (json['iterations'] as num?)?.toInt() ?? 0,
        firstAvgMs: _optDouble(json['first_avg_ms']),
        lastAvgMs: _optDouble(json['last_avg_ms']),
        gotWorse: json['got_worse'] as bool?,
      );
}

List<double> _dblList(dynamic v) {
  if (v == null) return <double>[];
  return (v as List).cast<num>().map((e) => e.toDouble()).toList();
}

double? _optDouble(dynamic v) => v == null ? null : (v as num).toDouble();

int? _optInt(dynamic v) => v == null ? null : (v as num).toInt();
