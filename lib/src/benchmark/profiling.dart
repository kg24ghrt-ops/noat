/// GPU shader profiling, frame-spike detection, bottleneck classification and
/// problem reporting for the NOAT benchmark.
///
/// This file is pure Dart (no Flutter) so every helper here is unit-testable
/// with plain `flutter_test` and is never shipped in non-PERF_HUD builds
/// (the whole `lib/src/benchmark/` folder is conditionally compiled via
/// [bool.fromEnvironment] in the page).
library;

/// Severity of a detected profiling problem.
enum ProfileProblemSeverity { info, warning, error, critical }

/// Category of a detected profiling problem.
enum ProfileProblemCategory { jank, spike, memory, shader, sustained, leak }

/// A single detected problem found during profiling.
///
/// [value] is the measured value and [threshold] is the limit it exceeded
/// (both null when not applicable). [scenarioIndex] names the scenario the
/// problem was observed in, or null for a whole-run problem.
class ProfileProblem {
  final String id;
  final String title;
  final String description;
  final ProfileProblemSeverity severity;
  final ProfileProblemCategory category;
  final double? value;
  final double? threshold;
  final int? scenarioIndex;

  ProfileProblem({
    required this.id,
    required this.title,
    required this.description,
    required this.severity,
    required this.category,
    this.value,
    this.threshold,
    this.scenarioIndex,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'id': id,
    'title': title,
    'description': description,
    'severity': severity.index,
    'category': category.index,
    'value': value,
    'threshold': threshold,
    'scenario_index': scenarioIndex,
  };

  factory ProfileProblem.fromJson(Map<String, dynamic> json) => ProfileProblem(
    id: json['id'] as String? ?? '',
    title: json['title'] as String? ?? '',
    description: json['description'] as String? ?? '',
    severity:
        ProfileProblemSeverity.values[(json['severity'] as int?)?.clamp(
              0,
              ProfileProblemSeverity.values.length - 1,
            ) ??
            0],
    category:
        ProfileProblemCategory.values[(json['category'] as int?)?.clamp(
              0,
              ProfileProblemCategory.values.length - 1,
            ) ??
            0],
    value: (json['value'] as num?)?.toDouble(),
    threshold: (json['threshold'] as num?)?.toDouble(),
    scenarioIndex: (json['scenario_index'] as num?)?.toInt(),
  );

  /// Human-readable severity label.
  String get severityLabel {
    switch (severity) {
      case ProfileProblemSeverity.info:
        return 'Info';
      case ProfileProblemSeverity.warning:
        return 'Warning';
      case ProfileProblemSeverity.error:
        return 'Error';
      case ProfileProblemSeverity.critical:
        return 'Critical';
    }
  }
}

/// A single frame that spiked beyond the normal frame-time distribution.
class FrameSpike {
  /// Index of the frame within the scenario's recorded samples.
  final int frameIndex;

  /// Total frame time in ms.
  final double frameMs;

  /// Build (CPU) portion in ms.
  final double buildMs;

  /// Raster (GPU) portion in ms.
  final double rasterMs;

  /// Whether the frame exceeded the refresh budget.
  final bool overBudget;

  /// Best-guess cause of the spike.
  final SpikeCause cause;

  FrameSpike({
    required this.frameIndex,
    required this.frameMs,
    required this.buildMs,
    required this.rasterMs,
    required this.overBudget,
    required this.cause,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'frame_index': frameIndex,
    'frame_ms': frameMs,
    'build_ms': buildMs,
    'raster_ms': rasterMs,
    'over_budget': overBudget,
    'cause': cause.index,
  };

  factory FrameSpike.fromJson(Map<String, dynamic> json) => FrameSpike(
    frameIndex: (json['frame_index'] as num?)?.toInt() ?? 0,
    frameMs: (json['frame_ms'] as num?)?.toDouble() ?? 0.0,
    buildMs: (json['build_ms'] as num?)?.toDouble() ?? 0.0,
    rasterMs: (json['raster_ms'] as num?)?.toDouble() ?? 0.0,
    overBudget: json['over_budget'] as bool? ?? false,
    cause:
        SpikeCause.values[(json['cause'] as int?)?.clamp(
              0,
              SpikeCause.values.length - 1,
            ) ??
            0],
  );
}

/// Best-guess cause of a frame spike.
enum SpikeCause {
  build, // CPU build work dominated
  raster, // GPU raster work dominated
  gpu, // GPU-bound (shader/texture)
  unknown,
}

/// Classification of where a scenario spends its frame time.
enum Bottleneck {
  buildBound, // CPU build is the dominant cost
  rasterBound, // GPU raster is the dominant cost
  gpuBound, // GPU-bound (shader compile / texture upload)
  balanced, // Neither side dominates
}

/// Timing profile for the GPU paper shader.
class GpuShaderProfile {
  /// Time (ms) to load the fragment program from the asset bundle.
  final double? shaderLoadTimeMs;

  /// Time (ms) spent compiling the shader (best-effort; measured as the delta
  /// between program load and first shader-backed frame).
  final double? shaderCompileTimeMs;

  /// Time (ms) to first frame rendered with the shader active.
  final double? firstShaderFrameMs;

  /// GPU rendering backend, assumed from build-time flags rather than detected
  /// from the running engine ('impeller', 'opengles', 'unknown').
  final String gpuBackend;

  /// Number of frames where shader compilation is suspected to have caused a
  /// hitch (compile spikes).
  final int compilationSpikes;

  /// Total time (ms) spent applying shader uniforms across all measured frames.
  final double uniformUpdateTimeMs;

  const GpuShaderProfile({
    this.shaderLoadTimeMs,
    this.shaderCompileTimeMs,
    this.firstShaderFrameMs,
    this.gpuBackend = 'unknown',
    this.compilationSpikes = 0,
    this.uniformUpdateTimeMs = 0.0,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'shader_load_time_ms': shaderLoadTimeMs,
    'shader_compile_time_ms': shaderCompileTimeMs,
    'first_shader_frame_ms': firstShaderFrameMs,
    'gpu_backend': gpuBackend,
    'compilation_spikes': compilationSpikes,
    'uniform_update_time_ms': uniformUpdateTimeMs,
  };

  factory GpuShaderProfile.fromJson(Map<String, dynamic> json) =>
      GpuShaderProfile(
        shaderLoadTimeMs: (json['shader_load_time_ms'] as num?)?.toDouble(),
        shaderCompileTimeMs: (json['shader_compile_time_ms'] as num?)
            ?.toDouble(),
        firstShaderFrameMs: (json['first_shader_frame_ms'] as num?)?.toDouble(),
        gpuBackend: json['gpu_backend'] as String? ?? 'unknown',
        compilationSpikes: (json['compilation_spikes'] as num?)?.toInt() ?? 0,
        uniformUpdateTimeMs:
            (json['uniform_update_time_ms'] as num?)?.toDouble() ?? 0.0,
      );
}

/// Aggregated profiling report for a whole benchmark run.
class ProfileReport {
  /// ISO-8601 timestamp when the report was generated.
  final String generatedAt;

  /// Device model.
  final String deviceModel;

  /// Android version.
  final String androidVersion;

  /// Display refresh rate in Hz.
  final double refreshRateHz;

  /// GPU rendering backend.
  final String gpuBackend;

  /// Shader profiling details.
  final GpuShaderProfile shader;

  /// All detected frame spikes, across all scenarios.
  final List<FrameSpike> spikes;

  /// All detected problems, sorted by severity (most severe first).
  final List<ProfileProblem> problems;

  /// Overall bottleneck classification for the run.
  final Bottleneck bottleneck;

  /// Total frames recorded across all scenarios.
  final int totalFrames;

  /// Total frames over the refresh budget across all scenarios.
  final int jankFrames;

  /// Percentage of frames over the refresh budget across all scenarios.
  final double jankPercent;

  /// Average frame time across all scenarios (ms).
  final double averageFrameMs;

  /// Worst single frame time across all scenarios (ms).
  final double worstFrameMs;

  ProfileReport({
    required this.generatedAt,
    required this.deviceModel,
    required this.androidVersion,
    required this.refreshRateHz,
    required this.gpuBackend,
    required this.shader,
    required this.spikes,
    required this.problems,
    required this.bottleneck,
    required this.totalFrames,
    required this.jankFrames,
    required this.jankPercent,
    required this.averageFrameMs,
    required this.worstFrameMs,
  });

  Map<String, dynamic> toJson() => <String, dynamic>{
    'generated_at': generatedAt,
    'device_model': deviceModel,
    'android_version': androidVersion,
    'refresh_rate_hz': refreshRateHz,
    'gpu_backend': gpuBackend,
    'shader': shader.toJson(),
    'spikes': spikes.map((s) => s.toJson()).toList(),
    'problems': problems.map((p) => p.toJson()).toList(),
    'bottleneck': bottleneck.index,
    'total_frames': totalFrames,
    'jank_frames': jankFrames,
    'jank_percent': jankPercent,
    'average_frame_ms': averageFrameMs,
    'worst_frame_ms': worstFrameMs,
  };

  factory ProfileReport.fromJson(Map<String, dynamic> json) => ProfileReport(
    generatedAt: json['generated_at'] as String? ?? '',
    deviceModel: json['device_model'] as String? ?? 'unknown',
    androidVersion: json['android_version'] as String? ?? 'unknown',
    refreshRateHz: (json['refresh_rate_hz'] as num?)?.toDouble() ?? 0.0,
    gpuBackend: json['gpu_backend'] as String? ?? 'unknown',
    shader: GpuShaderProfile.fromJson(
      (json['shader'] as Map?)?.cast<String, dynamic>() ?? <String, dynamic>{},
    ),
    spikes:
        (json['spikes'] as List?)
            ?.cast<Map<String, dynamic>>()
            .map(FrameSpike.fromJson)
            .toList() ??
        <FrameSpike>[],
    problems:
        (json['problems'] as List?)
            ?.cast<Map<String, dynamic>>()
            .map(ProfileProblem.fromJson)
            .toList() ??
        <ProfileProblem>[],
    bottleneck:
        Bottleneck.values[(json['bottleneck'] as int?)?.clamp(
              0,
              Bottleneck.values.length - 1,
            ) ??
            3],
    totalFrames: (json['total_frames'] as num?)?.toInt() ?? 0,
    jankFrames: (json['jank_frames'] as num?)?.toInt() ?? 0,
    jankPercent: (json['jank_percent'] as num?)?.toDouble() ?? 0.0,
    averageFrameMs: (json['average_frame_ms'] as num?)?.toDouble() ?? 0.0,
    worstFrameMs: (json['worst_frame_ms'] as num?)?.toDouble() ?? 0.0,
  );

  /// Problems sorted most-severe first, as a concise summary.
  List<ProfileProblem> get problemsBySeverity {
    final ordered = <ProfileProblem>[...problems];
    ordered.sort((a, b) {
      final sa = a.severity.index;
      final sb = b.severity.index;
      return sb.compareTo(sa);
    });
    return ordered;
  }

  /// Whether any critical or error problem was detected.
  bool get hasCriticalProblems => problems.any(
    (p) =>
        p.severity == ProfileProblemSeverity.critical ||
        p.severity == ProfileProblemSeverity.error,
  );
}

/// Detects frame spikes within a single scenario's frame-time samples.
///
/// A frame is a spike when it is both over the refresh budget and an outlier
/// versus the scenario's own distribution (more than [spikeMultiplier] times
/// the median absolute deviation, or above [budgetMultiplier] times the
/// budget). The cause is classified as build-dominated, raster-dominated or
/// GPU-bound by comparing the build and raster portions.
class SpikeDetector {
  /// Frames more than [spikeMultiplier] × MAD above the median are outliers.
  static const double spikeMultiplier = 3.0;

  /// Frames more than [budgetMultiplier] × the refresh budget always count as
  /// spikes.
  static const double budgetMultiplier = 1.5;

  /// Detect spikes in [frames] given per-frame [buildMs] and [rasterMs]
  /// samples and a [budgetMs].
  ///
  /// Returns spikes sorted by frame index. [frameOffset] is added to each
  /// spike's [FrameSpike.frameIndex] so spikes from multiple scenarios can be
  /// reported with scenario-relative indices.
  static List<FrameSpike> detect({
    required List<double> frames,
    required List<double> buildMs,
    required List<double> rasterMs,
    required double budgetMs,
    int frameOffset = 0,
  }) {
    if (frames.isEmpty) return <FrameSpike>[];

    final n = frames.length;
    final sorted = List<double>.from(frames)..sort();
    final median = sorted[(n - 1) ~/ 2];

    // Median absolute deviation.
    final deviations = frames.map((f) => (f - median).abs()).toList();
    final sortedDev = List<double>.from(deviations)..sort();
    final mad = sortedDev.isEmpty
        ? 0.0
        : sortedDev[(sortedDev.length - 1) ~/ 2];

    final outlierThreshold = median + spikeMultiplier * mad;
    final budgetSpikeThreshold = budgetMs * budgetMultiplier;

    final spikes = <FrameSpike>[];
    for (var i = 0; i < n; i++) {
      final frame = frames[i];
      final build = i < buildMs.length ? buildMs[i] : 0.0;
      final raster = i < rasterMs.length ? rasterMs[i] : 0.0;

      if (frame <= budgetMs && frame <= outlierThreshold && mad > 0) {
        continue; // not a spike
      }
      if (mad == 0 && frame <= budgetMs) {
        continue; // flat line, nothing over budget
      }

      final overBudget = frame > budgetMs;
      final isOutlier = mad > 0
          ? frame > outlierThreshold
          : frame > budgetSpikeThreshold;
      if (!overBudget && !isOutlier) {
        continue;
      }

      final cause = _classifySpike(build, raster, frame);
      spikes.add(
        FrameSpike(
          frameIndex: frameOffset + i,
          frameMs: frame,
          buildMs: build,
          rasterMs: raster,
          overBudget: overBudget,
          cause: cause,
        ),
      );
    }
    return spikes;
  }

  static SpikeCause _classifySpike(double build, double raster, double total) {
    if (total <= 0) return SpikeCause.unknown;
    final buildShare = build / total;
    final rasterShare = raster / total;
    if (buildShare > 0.55 && build > raster) {
      return SpikeCause.build;
    }
    if (rasterShare > 0.55 && raster > build) {
      return SpikeCause.raster;
    }
    // GPU-bound: raster dominates overall but build is small relative to it.
    if (raster > build * 1.5) {
      return SpikeCause.gpu;
    }
    return SpikeCause.unknown;
  }
}

/// Classifies where a scenario spends its frame time.
class BottleneckClassifier {
  /// Classify based on average build vs raster time.
  ///
  /// If one side is more than [dominanceRatio] times the other, that side is
  /// the bottleneck. If raster is high and build is low, it's GPU-bound.
  static Bottleneck classify({
    required double buildAvgMs,
    required double rasterAvgMs,
  }) {
    if (buildAvgMs <= 0 && rasterAvgMs <= 0) {
      return Bottleneck.balanced;
    }
    if (buildAvgMs > rasterAvgMs * 1.3) {
      return Bottleneck.buildBound;
    }
    if (rasterAvgMs > buildAvgMs * 1.3) {
      return Bottleneck.rasterBound;
    }
    // Both comparable but high: GPU-bound if raster is the larger of the two.
    if (rasterAvgMs >= buildAvgMs && rasterAvgMs > 0) {
      return Bottleneck.gpuBound;
    }
    return Bottleneck.balanced;
  }
}

/// Builds a [ProfileReport] from a list of [ScenarioResult]s plus run-level
/// metadata and shader profiling.
class ProfileReportBuilder {
  ProfileReportBuilder({
    required this.deviceModel,
    required this.androidVersion,
    required this.refreshRateHz,
    required this.gpuBackend,
    required this.scenarios,
    this.sustained,
    this.shader = const GpuShaderProfile(),
    this.totalFrames = 0,
    this.jankFrames = 0,
    this.averageFrameMs = 0.0,
    this.worstFrameMs = 0.0,
  });

  final String deviceModel;
  final String androidVersion;
  final double refreshRateHz;
  final String gpuBackend;
  final List<dynamic> scenarios; // ScenarioResult-like objects
  final dynamic sustained; // SustainedResult-like (whole-run heat result)
  final GpuShaderProfile shader;
  final int totalFrames;
  final int jankFrames;
  final double averageFrameMs;
  final double worstFrameMs;

  /// Detect problems across all scenarios and build the report.
  ProfileReport build({required String generatedAt}) {
    final problems = <ProfileProblem>[];
    final spikes = <FrameSpike>[];
    var spikeOffset = 0;

    var runJank = 0;
    var runFrames = 0;

    for (var i = 0; i < scenarios.length; i++) {
      final s = scenarios[i];
      final frameMs = _numList(s.frameMs);
      final buildMs = _numList(s.buildMs);
      final rasterMs = _numList(s.rasterMs);
      final budget = (s.budgetMs as num?)?.toDouble() ?? 16.7;

      runFrames += frameMs.length;
      runJank += (s.jankCount as num?)?.toInt() ?? 0;

      // Spikes in this scenario.
      final scenarioSpikes = SpikeDetector.detect(
        frames: frameMs.cast<double>(),
        buildMs: buildMs.cast<double>(),
        rasterMs: rasterMs.cast<double>(),
        budgetMs: budget,
        frameOffset: spikeOffset,
      );
      spikes.addAll(scenarioSpikes);
      spikeOffset += frameMs.length;

      // Jank problem.
      final jankPercent = (s.jankPercent as num?)?.toDouble() ?? 0.0;
      if (jankPercent > 0) {
        problems.add(
          ProfileProblem(
            id: 'jank-scenario-${s.index}',
            title: 'Jank in "${s.name}"',
            description:
                '${jankPercent.toStringAsFixed(1)}% of frames exceeded the '
                '${budget.toStringAsFixed(1)} ms budget (${s.jankCount} of '
                '${frameMs.length} frames).',
            severity: jankPercent > 25
                ? ProfileProblemSeverity.critical
                : jankPercent > 10
                ? ProfileProblemSeverity.error
                : ProfileProblemSeverity.warning,
            category: ProfileProblemCategory.jank,
            value: jankPercent,
            threshold: 0.0,
            scenarioIndex: s.index,
          ),
        );
      }

      // Spike problem.
      if (scenarioSpikes.isNotEmpty) {
        final worst = scenarioSpikes.reduce(
          (a, b) => a.frameMs > b.frameMs ? a : b,
        );
        problems.add(
          ProfileProblem(
            id: 'spike-scenario-${s.index}',
            title: 'Frame spikes in "${s.name}"',
            description:
                '${scenarioSpikes.length} spike(s) detected; worst frame '
                '${worst.frameMs.toStringAsFixed(1)} ms '
                '(${worst.cause.toString().split('.').last}).',
            severity: worst.frameMs > budget * 3
                ? ProfileProblemSeverity.critical
                : worst.frameMs > budget * 2
                ? ProfileProblemSeverity.error
                : ProfileProblemSeverity.warning,
            category: ProfileProblemCategory.spike,
            value: worst.frameMs,
            threshold: budget,
            scenarioIndex: s.index,
          ),
        );
      }

      // Memory growth problem.
      final grew = s.imageCountGrew as bool? ?? false;
      if (grew) {
        problems.add(
          ProfileProblem(
            id: 'memory-growth-scenario-${s.index}',
            title: 'Image cache growth in "${s.name}"',
            description:
                'The ui.Image count grew across repeats, indicating a possible '
                'image-cache leak.',
            severity: ProfileProblemSeverity.error,
            category: ProfileProblemCategory.memory,
            scenarioIndex: s.index,
          ),
        );
      }

      // Exception problem.
      final exc = s.exceptionOccurred as bool? ?? false;
      if (exc) {
        problems.add(
          ProfileProblem(
            id: 'exception-scenario-${s.index}',
            title: 'Exception in "${s.name}"',
            description: s.exceptionMessage as String? ?? 'Unknown exception.',
            severity: ProfileProblemSeverity.critical,
            category: ProfileProblemCategory.shader,
            scenarioIndex: s.index,
          ),
        );
      }

      // Used-image-after-dispose problem.
      final usedAfterDispose = s.usedImageAfterDispose as bool? ?? false;
      if (usedAfterDispose) {
        problems.add(
          ProfileProblem(
            id: 'used-after-dispose-scenario-${s.index}',
            title: 'Used image after dispose in "${s.name}"',
            description:
                'A cached image was accessed after being disposed, which can '
                'cause crashes or visual corruption.',
            severity: ProfileProblemSeverity.critical,
            category: ProfileProblemCategory.memory,
            scenarioIndex: s.index,
          ),
        );
      }
    }

    // Sustained (heat) regression problem.
    final sustained = this.sustained;
    if (sustained != null) {
      final gotWorse = sustained.gotWorse as bool? ?? false;
      final first = (sustained.firstAvgMs as num?)?.toDouble();
      final last = (sustained.lastAvgMs as num?)?.toDouble();
      if (gotWorse && first != null && last != null) {
        problems.add(
          ProfileProblem(
            id: 'sustained-regression',
            title: 'Sustained performance regression (heat)',
            description:
                'Frame time rose from ${first.toStringAsFixed(1)} ms to '
                '${last.toStringAsFixed(1)} ms over the sustained run '
                '(${((last - first) / first * 100).toStringAsFixed(1)}% worse), '
                'indicating thermal throttling or a memory leak.',
            severity: ProfileProblemSeverity.error,
            category: ProfileProblemCategory.sustained,
          ),
        );
      }
    }

    // Shader problems.
    if (shader.compilationSpikes > 0) {
      problems.add(
        ProfileProblem(
          id: 'shader-compile-spikes',
          title: 'Shader compilation spikes',
          description:
              '${shader.compilationSpikes} frame(s) showed signs of GPU shader '
              'compilation hitch.',
          severity: ProfileProblemSeverity.warning,
          category: ProfileProblemCategory.shader,
          value: shader.compilationSpikes.toDouble(),
        ),
      );
    }
    if (shader.shaderLoadTimeMs != null && shader.shaderLoadTimeMs! > 500) {
      problems.add(
        ProfileProblem(
          id: 'shader-slow-load',
          title: 'Slow shader load',
          description:
              'The GPU paper shader took ${shader.shaderLoadTimeMs!.toStringAsFixed(0)} ms '
              'to load from the asset bundle.',
          severity: ProfileProblemSeverity.warning,
          category: ProfileProblemCategory.shader,
          value: shader.shaderLoadTimeMs,
          threshold: 500.0,
        ),
      );
    }

    problems.sort((a, b) {
      final sa = a.severity.index;
      final sb = b.severity.index;
      return sb.compareTo(sa);
    });

    final bottleneck = _overallBottleneck(scenarios);
    final jankPercent = runFrames == 0 ? 0.0 : (runJank / runFrames) * 100.0;

    return ProfileReport(
      generatedAt: generatedAt,
      deviceModel: deviceModel,
      androidVersion: androidVersion,
      refreshRateHz: refreshRateHz,
      gpuBackend: gpuBackend,
      shader: shader,
      spikes: spikes,
      problems: problems,
      bottleneck: bottleneck,
      totalFrames: runFrames,
      jankFrames: runJank,
      jankPercent: jankPercent,
      averageFrameMs: averageFrameMs,
      worstFrameMs: worstFrameMs,
    );
  }

  Bottleneck _overallBottleneck(List<dynamic> scenarios) {
    double buildSum = 0, rasterSum = 0;
    var count = 0;
    for (final s in scenarios) {
      final ba = (s.buildAvg as num?)?.toDouble();
      final ra = (s.rasterAvg as num?)?.toDouble();
      if (ba != null && ra != null) {
        buildSum += ba;
        rasterSum += ra;
        count++;
      }
    }
    if (count == 0) return Bottleneck.balanced;
    return BottleneckClassifier.classify(
      buildAvgMs: buildSum / count,
      rasterAvgMs: rasterSum / count,
    );
  }

  List<double> _numList(dynamic v) {
    if (v == null) return <double>[];
    return (v as List).cast<num>().map((e) => e.toDouble()).toList();
  }
}
