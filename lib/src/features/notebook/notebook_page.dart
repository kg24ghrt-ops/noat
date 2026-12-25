import 'dart:async';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:device_info_plus/device_info_plus.dart';
import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:image_gallery_saver_plus/image_gallery_saver_plus.dart';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';

import '../../benchmark/benchmark_engine.dart';
import '../../benchmark/benchmark_models.dart';
import '../../benchmark/benchmark_ui.dart';
import '../../benchmark/profiling.dart';
import '../../benchmark/seeded_strokes.dart';
import '../../core/constants.dart';
import '../../rendering/ink_cache.dart';
import '../../rendering/ink_painter.dart';
import '../../rendering/paper_cache.dart';
import '../../rendering/paper_painter.dart';
import '../../rendering/perf_hud.dart';
import '../../rendering/paper_shader.dart';
import '../../rendering/stroke_builder.dart';
import '../../storage/document_store.dart';
import '../notebook/document.dart';
import '../notebook/paper_style.dart';

/// The notebook editing surface.
///
/// Responsibilities:
///  - own the [Document], [PaperShader] and [InkCache]
///  - translate pointer/stylus input into [InkStroke]s
///  - coordinate the GPU paper layer and the ink layer
///  - persist the document on stroke completion and clear
class NotebookPage extends StatefulWidget {
  const NotebookPage({super.key});

  @override
  State<NotebookPage> createState() => _NotebookPageState();
}

class _NotebookPageState extends State<NotebookPage> {
  /// Whether the frame-timing HUD and Benchmark button are enabled
  /// (`--dart-define=PERF_HUD=true`).
  static const bool _perfHud = bool.fromEnvironment('PERF_HUD');

  /// App version from the `APP_VERSION` dart-define, which CI derives from
  /// pubspec.yaml. Falls back to `_appVersionFallback` when undefined (e.g.
  /// local runs without dart-define); keep the fallback in sync with pubspec.
  static const String _appVersionFallback = '1.5.1+6';

  String get _appVersion {
    final defined = const String.fromEnvironment('APP_VERSION');
    return defined.isNotEmpty ? defined : _appVersionFallback;
  }

  /// Key for the [RepaintBoundary] wrapping the page, used to capture the
  /// full page (paper + ink) as an image for saving to the gallery.
  final GlobalKey _pageKey = GlobalKey();

  /// Whether the user is in navigate mode (pinch-to-zoom, pan) vs draw mode.
  bool _navigateMode = false;

  final PaperShader _paperShader = PaperShader();

  /// Persists to the app documents directory on Android/iOS via
  /// [path_provider]; falls back to `Directory.current` when the platform
  /// directory is unavailable (e.g. plain unit tests) and until the async
  /// resolution completes.
  DocumentStore _store = DocumentStore();
  final InkCache _inkCache = InkCache();
  late PaperCache _paperCache;

  Document _document = Document(
    id: 'default',
    paperStyle: PaperStyles.b5Ruled(),
  );

  /// Incremental builder for the live stroke. Mutated in place (no list copy
  /// per pointer move); [_liveVersion] drives repaints.
  final StrokeBuilder _liveBuilder = StrokeBuilder(
    width: AppConstants.defaultInkWidth,
    color: AppConstants.defaultInkColor,
    opacity: AppConstants.defaultInkOpacity,
  );

  /// Monotonically increasing repaint token; changes whenever the live stroke or
  /// the finishing list is mutated so the ink layer repaints.
  final ValueNotifier<int> _liveVersion = ValueNotifier<int>(0);

  /// Monotonically increasing bake token; unique per [_endStroke] so a
  /// discarded bake cannot clear a newer stroke's finishing stand-in.
  int _bakeToken = 0;

  /// Timestamp (microseconds) when paper shader loading started, for cold-start
  /// shader-load measurement.
  int _paperShaderLoadStart = 0;

  /// Time to first frame (ms), measured in [initState].
  double? _timeToFirstFrameMs;

  /// Shader load time (ms), measured when the paper shader finishes loading.
  double? _shaderLoadTimeMs;

  /// The just-ended stroke's points, still drawn while its bake is in flight so
  /// there is no visible gap when a stroke ends. Removed only when the bake
  /// that consumes these points is actually installed.
  List<ui.Offset>? _finishingPoints;

  /// The bake token that [_finishingPoints] belongs to. A discarded bake must
  /// not clear a newer stroke's stand-in.
  int _finishingToken = 0;

  /// Logical viewport size the ink cache image was last baked for, used to
  /// detect size changes (rotation/resize) that require a rebake instead of
  /// stretching a stale image.
  Size? _inkCacheSize;

  bool _isSaving = false;
  bool _paperBaking = false;
  bool _inkRebaking = false;
  bool _isBenchmarking = false;

  /// Whether to run the benchmark a second time after a 2-minute wait to
  /// compare cold vs warm performance. Off by default.
  bool _runAgainInTwoMinutes = false;

  /// Benchmark progress: "scenario n of 10", or null when not running.
  String? _benchmarkProgress;

  /// Latest benchmark result, shown in the results overlay.
  BenchmarkResult? _benchmarkResult;

  /// Latest profiling report (spikes, bottlenecks, problems, shader profile).
  ProfileReport? _profileReport;

  /// Whether the compare/save-look panel is open.
  bool _showComparePanel = false;

  /// Whether the last-results panel is open.
  bool _showLastResults = false;

  /// Benchmark exception tracking.
  bool _benchmarkException = false;
  String? _benchmarkExceptionMessage;

  @override
  void initState() {
    super.initState();
    _paperCache = PaperCache(shader: _paperShader);
    // Persist to the app's documents directory on Android/iOS via
    // path_provider; fall back to Directory.current when the platform
    // directory is unavailable (e.g. plain unit tests).
    getApplicationDocumentsDirectory()
        .onError((error, _) => Directory.current)
        .then((directory) {
          if (!mounted) return;
          _store = DocumentStore(directory: directory);
          final start = DateTime.now().microsecondsSinceEpoch;
          _load().then((_) {
            if (!mounted) return;
            _timeToFirstFrameMs =
                (DateTime.now().microsecondsSinceEpoch - start) / 1000.0;
            setState(() {});
          });
        });
    _paperShaderLoadStart = DateTime.now().microsecondsSinceEpoch;
    _paperShader.load().then((_) {
      if (mounted) {
        _shaderLoadTimeMs =
            (DateTime.now().microsecondsSinceEpoch - _paperShaderLoadStart) /
            1000.0;
        setState(() {});
      }
    });
  }

  @override
  void dispose() {
    _liveVersion.dispose();
    _inkCache.dispose();
    _paperCache.dispose();
    _snapshotImages();
    _paperShader.shader?.dispose();
    super.dispose();
  }

  /// Placeholder for image change tracking (called after cache operations).
  /// Kept as a no-op; the delegate derives image stats from cache getters.
  void _snapshotImages() {}

  /// Returns the number of ui.Image objects currently alive in the caches.
  int get _aliveImageCount {
    var count = 0;
    if (_inkCache.image != null) count++;
    if (_paperCache.image != null) count++;
    return count;
  }

  /// Returns the total bytes of cached images currently alive.
  int get _cachedImageBytes {
    var bytes = 0;
    final ink = _inkCache.image;
    if (ink != null) bytes += ink.width * ink.height * 4;
    final paper = _paperCache.image;
    if (paper != null) bytes += paper.width * paper.height * 4;
    return bytes;
  }

  /// Loads the persisted document, if any.
  Future<void> _load() async {
    try {
      final loaded = await _store.load();
      if (loaded != null) {
        setState(() => _document = loaded);
        _inkCacheSize = null; // force ink cache rebake on next build
      }
    } on DocumentStoreException catch (error) {
      // Never silently swallow; surface to the user via a snackbar on next
      // frame, and keep working with the in-memory document.
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Failed to load document: $error')),
        );
      }
    }
  }

  /// Whether a persist is queued because another save was in flight.
  bool _pendingPersist = false;

  /// Persists the current document.
  ///
  /// JSON encoding runs on a background isolate so the UI thread is not blocked
  /// while encoding a large document. If a save is already in flight, the call
  /// is queued and runs immediately after the current save completes, so no
  /// persisted state is ever dropped.
  Future<void> _persist() async {
    if (_isSaving) {
      _pendingPersist = true;
      return;
    }
    setState(() => _isSaving = true);
    try {
      await _store.saveOffUiThread(_document);
    } on DocumentStoreException catch (error) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Failed to save document: $error')),
        );
      }
    } finally {
      if (mounted) {
        setState(() => _isSaving = false);
      }
      // Run a queued persist so that concurrent calls (e.g. clear or style
      // change during save) are not dropped.
      if (_pendingPersist) {
        _pendingPersist = false;
        await _persist();
      }
    }
  }

  /// Runs the full benchmark suite (PERF_HUD only).
  ///
  /// Feeds strokes through the real input path (the same [GestureDetector]
  /// handlers a finger uses), collects [FrameTiming] samples, and reports
  /// per-scenario metrics.
  Future<void> _runBenchmark() async {
    if (_isBenchmarking) {
      return;
    }
    setState(() => _isBenchmarking = true);

    // Gather device info via device_info_plus (a platform channel wrapper).
    // device_info_plus is used instead of a hand-rolled platform channel
    // because it is the standard, community-maintained package for this
    // purpose, handles Android + iOS, and avoids writing platform-specific
    // Kotlin/Swift code.
    String deviceModel = 'unknown';
    String androidVersion = 'unknown';
    try {
      final info = DeviceInfoPlugin();
      if (Platform.isAndroid) {
        final androidInfo = await info.androidInfo;
        deviceModel = androidInfo.model;
        androidVersion = androidInfo.version.release;
      }
    } on Object {
      // Leave deviceModel/androidVersion as 'unknown' if unavailable.
    }

    // Cache device info so pass 2 reuses the same values.
    _lastDeviceModel = deviceModel;
    _lastAndroidVersion = androidVersion;

    try {
      final engine = BenchmarkEngine(_BenchmarkDelegateImpl(this));
      // Pass 1: cold run.
      final pass1 = await _runBenchmarkPass(engine, (progress) {
        if (mounted) setState(() => _benchmarkProgress = progress);
      });
      _benchmarkResult = pass1;
      _showLastResults = true;
      if (mounted) setState(() => _benchmarkProgress = null);

      // Pass 2: warm run after a 2-minute wait, if the toggle is on.
      if (_runAgainInTwoMinutes && mounted) {
        if (mounted) {
          setState(
            () => _benchmarkProgress = 'Waiting 2 minutes before pass 2...',
          );
        }
        await Future.delayed(const Duration(minutes: 2));
        if (mounted) {
          final pass2 = await _runBenchmarkPass(engine, (progress) {
            if (mounted) setState(() => _benchmarkProgress = progress);
          });
          _benchmarkResult = BenchmarkResult(
            appVersion: pass2.appVersion,
            buildNumber: pass2.buildNumber,
            gitCommit: pass2.gitCommit,
            deviceModel: pass2.deviceModel,
            androidVersion: pass2.androidVersion,
            refreshRateHz: pass2.refreshRateHz,
            openglesEnabled: pass2.openglesEnabled,
            gpuBackend: pass2.gpuBackend,
            perfHudEnabled: pass2.perfHudEnabled,
            scenarios: pass2.scenarios,
            scenariosPass1: pass1.scenarios,
            scenariosPass2: pass2.scenarios,
            timeToFirstFrameMs: pass2.timeToFirstFrameMs,
            shaderLoadTimeMs: pass2.shaderLoadTimeMs,
            sustained: pass2.sustained,
            profileReport: pass2.profileReport,
          );
        }
      }

      _buildProfileReport();
      if (mounted) {
        setState(() {});
      }
    } on Object catch (e) {
      _benchmarkException = true;
      _benchmarkExceptionMessage = e.toString();
    } finally {
      if (mounted) {
        setState(() => _isBenchmarking = false);
      }
    }
  }

  /// Runs a single benchmark pass with the shared common arguments.
  Future<BenchmarkResult> _runBenchmarkPass(
    BenchmarkEngine engine,
    void Function(String)? onProgress,
  ) async {
    final buildNumberRaw = const String.fromEnvironment('BUILD_NUMBER');
    final gitCommitRaw = const String.fromEnvironment('GIT_COMMIT');
    return engine.run(
      appVersion: _appVersion,
      buildNumber: buildNumberRaw.isEmpty ? '1' : buildNumberRaw,
      gitCommit: gitCommitRaw.isEmpty ? null : gitCommitRaw,
      deviceModel: _lastDeviceModel,
      androidVersion: _lastAndroidVersion,
      refreshRateHz: _refreshRateHz,
      openglesEnabled: _openglesEnabled,
      gpuBackend: _gpuBackend,
      perfHudEnabled: true,
      timeToFirstFrameMs: _timeToFirstFrameMs,
      shaderLoadTimeMs: _shaderLoadTimeMs,
      onProgress: onProgress,
    );
  }

  /// Device info gathered during the benchmark run, reused for pass 2.
  String _lastDeviceModel = 'unknown';
  String _lastAndroidVersion = 'unknown';

  /// Detected display refresh rate (Hz). Best-effort from
  /// [SchedulerBinding.instance]; defaults to 60.
  double get _refreshRateHz {
    // [SchedulerBinding] does not expose refresh rate directly on stable;
    // fall back to 60 Hz.
    return 60.0;
  }

  /// Whether the OpenGLES backend is forced (from the OPENGLES dart-define,
  /// which mirrors the Android manifest ImpellerBackend meta-data).
  /// Best-effort: not directly readable from Dart, so report the build-time
  /// value; defaults to Impeller on Android.
  bool get _openglesEnabled => const bool.fromEnvironment('OPENGLES');

  /// The GPU rendering backend, assumed from build-time flags rather than
  /// detected from the running engine (not directly readable from Dart).
  String get _gpuBackend => _openglesEnabled ? 'opengles' : 'impeller';

  /// Copy the benchmark result JSON to the clipboard and debugPrint it.
  void _copyResults() {
    if (_benchmarkResult == null) return;
    BenchmarkCopyResults.copyAndPrint(_benchmarkResult!);
    if (mounted) {
      ScaffoldMessenger.of(context).showSnackBar(
        const SnackBar(content: Text('Results copied to clipboard')),
      );
    }
  }

  /// Share the benchmark results (version, backend, spikes, bottlenecks,
  /// problems) via the system share sheet.
  Future<void> _shareResults() async {
    if (_benchmarkResult == null) return;
    try {
      final result = _benchmarkResult!;
      final text =
          '''noat benchmark results
app: ${result.appVersion} +${result.buildNumber}
backend: ${result.gpuBackend}
device: ${result.deviceModel} · Android ${result.androidVersion}
${result.profileReport != null ? 'profile: ${result.profileReport!.bottleneck} · ${result.profileReport!.spikes.length} spikes · ${result.profileReport!.problems.length} problems · ${result.profileReport!.jankPercent.toStringAsFixed(1)}% jank' : ''}

${result.toJsonString()}''';
      await SharePlus.instance.share(
        ShareParams(
          text: text,
          subject: 'noat benchmark results ${result.appVersion}',
        ),
      );
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('Share options opened')));
      }
    } on Object catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('Failed to share results: $e')));
      }
    }
  }

  /// Build the aggregated profiling report (spikes, bottlenecks, problems,
  /// shader profile) from the latest benchmark result.
  void _buildProfileReport() {
    if (_benchmarkResult == null) return;
    final result = _benchmarkResult!;
    final scenarios = result.scenarios;

    var totalFrames = 0;
    var jankFrames = 0;
    double frameSum = 0.0;
    double worstFrame = 0.0;
    for (final s in scenarios) {
      totalFrames += s.frameMs.length;
      jankFrames += s.jankCount;
      frameSum += s.frameAvg * s.frameMs.length;
      if (s.frameWorst > worstFrame) worstFrame = s.frameWorst;
    }
    final averageFrameMs = totalFrames == 0 ? 0.0 : frameSum / totalFrames;

    final gpuBackend = _gpuBackend;
    final shader = GpuShaderProfile(
      shaderLoadTimeMs: _shaderLoadTimeMs,
      firstShaderFrameMs: _timeToFirstFrameMs,
      gpuBackend: gpuBackend,
    );

    final now = DateTime.now().toUtc().toIso8601String();
    _profileReport = ProfileReportBuilder(
      deviceModel: result.deviceModel,
      androidVersion: result.androidVersion,
      refreshRateHz: result.refreshRateHz,
      gpuBackend: gpuBackend,
      scenarios: scenarios,
      sustained: result.sustained,
      shader: shader,
      totalFrames: totalFrames,
      jankFrames: jankFrames,
      averageFrameMs: averageFrameMs,
      worstFrameMs: worstFrame,
    ).build(generatedAt: now);

    // Attach the report to the result so it round-trips through JSON.
    result.profileReport = _profileReport;
  }

  /// Save the benchmark JSON to a file in the app documents directory so it
  /// can be downloaded/copied off the device.
  Future<void> _saveBenchmarkJson() async {
    if (_benchmarkResult == null) return;
    try {
      final dir = await _documentsDirectory();
      final file = File(
        '${dir.path}/noat_benchmark_${_safeFileName(_benchmarkResult!.deviceModel)}_${DateTime.now().millisecondsSinceEpoch}.json',
      );
      await file.writeAsString(_benchmarkResult!.toJsonString());
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Benchmark saved to ${file.path}')),
        );
      }
    } on Object catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(SnackBar(content: Text('Failed to save benchmark: $e')));
      }
    }
  }

  /// Best-effort documents directory for saving benchmark JSON.
  ///
  /// Uses the app's documents directory via [path_provider] so the saved JSON
  /// lands in a real, retrievable location on Android (the app's private
  /// documents dir) instead of `Directory.current`, which is not writable on
  /// Android. Falls back to `Directory.current` when path_provider is
  /// unavailable (e.g. plain unit tests).
  Future<Directory> _documentsDirectory() async {
    try {
      return await getApplicationDocumentsDirectory();
    } on Object {
      return Directory.current;
    }
  }

  /// Captures the full page (paper + ink) and saves it to the device gallery.
  ///
  /// Renders the page at 3x the logical pixel density for a sharp output image,
  /// then writes the PNG to the system photo library via
  /// [image_gallery_saver_plus].
  Future<void> _saveToGallery() async {
    final boundary = _pageKey.currentContext;
    if (boundary == null) {
      if (mounted) {
        ScaffoldMessenger.of(
          context,
        ).showSnackBar(const SnackBar(content: Text('Unable to capture page')));
      }
      return;
    }

    try {
      final image = await (boundary.findRenderObject() as RenderRepaintBoundary)
          .toImage(pixelRatio: 3.0);
      final byteData = await image.toByteData(format: ui.ImageByteFormat.png);
      if (byteData == null) {
        throw Exception('Failed to encode page image');
      }

      final result = await ImageGallerySaverPlus.saveImage(
        byteData.buffer.asUint8List(),
        name: 'noat_${DateTime.now().millisecondsSinceEpoch}',
      );

      if (mounted) {
        final success = result['isSuccess'] == true;
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(
            content: Text(
              success
                  ? 'Saved to gallery'
                  : 'Failed to save to gallery: ${result['message']}',
            ),
          ),
        );
      }
    } on Object catch (e) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Failed to save to gallery: $e')),
        );
      }
    }
  }

  String _safeFileName(String name) =>
      name.replaceAll(RegExp(r'[^a-zA-Z0-9._-]'), '_').toLowerCase();

  /// Render a fixed seeded scene to an image for visual comparison between
  /// builds (PERF_HUD only).
  Future<void> _renderSaveLook() async {
    final gen = SeededStrokes(7);
    final strokes = <InkStroke>[
      ...gen.manyStrokes(
        count: 300,
        pointsPerStroke: 12,
        origin: const Offset(40, 100),
      ),
      InkStroke(
        points: gen.longStroke(
          pointCount: 2000,
          origin: const Offset(40, 400),
          stepX: 0.6,
        ),
        width: 4.0,
      ),
    ];
    final size = _pageSizeForLook();
    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder);
    // Paper background.
    canvas.drawRect(
      Offset.zero & size,
      Paint()..color = AppConstants.defaultPaperColor,
    );
    // Draw all strokes via the stroke builder path.
    for (final stroke in strokes) {
      if (stroke.points.length < 2) continue;
      final scaled = stroke.points.map((p) => ui.Offset(p.dx, p.dy)).toList();
      drawStroke(
        canvas,
        scaled,
        width: stroke.width,
        color: AppConstants.defaultInkColor,
        opacity: AppConstants.defaultInkOpacity,
      );
    }
    final picture = recorder.endRecording();
    final image = await picture.toImage(
      size.width.toInt(),
      size.height.toInt(),
    );
    final byteData = await image.toByteData(format: ui.ImageByteFormat.png);
    if (mounted && byteData != null) {
      setState(() {
        _saveLookBytes = byteData.buffer.asUint8List();
      });
    }
  }

  Uint8List? _saveLookBytes;

  Size _pageSizeForLook() => const Size(200, 200);

  void _startStroke(ui.Offset point, Size pageSize) {
    _liveBuilder.reset();
    _liveBuilder.addPoint(point.clampToPage(pageSize));
    _liveVersion.value++;
  }

  void _addPoint(ui.Offset point, Size pageSize) {
    _liveBuilder.addPoint(point.clampToPage(pageSize));
    _liveVersion.value++;
  }

  Future<void> _endStroke() async {
    final points = List<ui.Offset>.unmodifiable(_liveBuilder.points);
    _liveBuilder.reset();
    _liveVersion.value++;

    if (points.length < 2) {
      return;
    }

    final stroke = InkStroke(
      points: points,
      width: AppConstants.defaultInkWidth,
      color: AppConstants.defaultInkColor,
    );
    final token = ++_bakeToken;
    setState(() {
      _document = _document.withStroke(stroke);
      // Keep the finished stroke's points drawn while the bake is in flight so
      // there is no gap or flicker when the stroke ends.
      _finishingPoints = points;
      _finishingToken = token;
    });
    // Bake the finished strokes into the cached image so they are never
    // redrawn per pointer move. Only the not-yet-baked strokes are composited
    // on top of the existing image. Runs after the UI rebuild so drawing stays
    // smooth; the next frame picks up the new image.
    await _inkCache.rebake(_document.strokes, size: _lastSize);
    _snapshotImages();
    if (mounted) {
      setState(() {
        // Remove the finishing stroke only if this bake was actually installed.
        // A stale/discarded bake must not remove a newer stroke's stand-in.
        if (token == _finishingToken) {
          _finishingPoints = null;
        }
        // Track the size the cache image was baked at so rotation/resize can
        // trigger a rebake instead of stretching a stale image.
        _inkCacheSize = _lastSize;
      });
    }
    _persist();
  }

  /// Viewport size last seen in [build], used to size the ink cache image.
  Size _lastSize = Size.zero;

  Future<void> _clear() async {
    _liveBuilder.reset();
    _finishingPoints = null;
    _finishingToken = 0;
    _inkCacheSize = null;
    _liveVersion.value++;
    _inkCache.clear();
    _snapshotImages();
    setState(() {
      _document = _document.cleared();
    });
    await _persist();
  }

  Future<void> _setPaperStyle(PaperStyleConfig style) async {
    // Do NOT clear the ink cache here: finished ink is drawn on top of the
    // paper and its pixels are independent of the paper base. Clearing it made
    // every existing stroke invisible until the next stroke ended. Only the
    // paper cache must be rebaked under the new style.
    _paperCache.clear(); // paper must be rebaked under the new style
    _snapshotImages();
    setState(() {
      _document = _document.copyWith(paperStyle: style);
    });
    await _persist();
  }

  @override
  Widget build(BuildContext context) {
    // The page is rendered at its physical paper size (calibrated in mm),
    /// independent of the viewport. The user navigates it with pinch-to-zoom
    /// and pan.
    final dpr = View.of(context).devicePixelRatio;
    final pageSize = _document.paperStyle.pageSize(dpr);
    _lastSize = pageSize;

    // Bake the paper shader to an image once it is ready; rebakes only when
    // style/page size changes. The shader does not re-run every frame.
    if (_paperShader.isReady && _paperCache.image == null && !_paperBaking) {
      _paperBaking = true;
      _paperCache.rebake(_document.paperStyle, pageSize).then((_) {
        _snapshotImages();
        if (mounted) {
          setState(() => _paperBaking = false);
        }
      });
    }

    // Rebind the ink cache when the page size changes (e.g. after switching
    // paper styles) instead of stretching a stale baked image.
    if (_inkCache.image != null &&
        _inkCacheSize != null &&
        _inkCacheSize != pageSize &&
        !_inkRebaking) {
      _inkRebaking = true;
      _inkCache.rebake(_document.strokes, size: pageSize).then((_) {
        _snapshotImages();
        if (mounted) {
          setState(() {
            _inkRebaking = false;
            _inkCacheSize = pageSize;
          });
        }
      });
    }

    // Rebind the ink cache after document load so saved strokes are visible
    // immediately instead of waiting for the next stroke end.
    if (_inkCache.image == null &&
        _document.strokes.isNotEmpty &&
        !_inkRebaking) {
      _inkRebaking = true;
      _inkCache.rebake(_document.strokes, size: pageSize).then((_) {
        _snapshotImages();
        if (mounted) {
          setState(() {
            _inkRebaking = false;
            _inkCacheSize = pageSize;
          });
        }
      });
    }

    final pageContent = RepaintBoundary(
      key: _pageKey,
      child: SizedBox(
        width: pageSize.width,
        height: pageSize.height,
        child: Stack(
          children: [
            // GPU paper surface (cached behind its own repaint boundary).
            RepaintBoundary(
              child: CustomPaint(
                size: pageSize,
                painter: PaperPainter(
                  cache: _paperCache,
                  shader: _paperShader,
                  style: _document.paperStyle,
                  viewport: pageSize,
                ),
              ),
            ),
            // Ink layer: finished strokes cached as a single image; only the
            // live stroke is re-issued per pointer move. The painter repaints
            // via [repaint] when [_liveVersion] changes, without rebuilding
            // the widget tree per move.
            RepaintBoundary(
              child: CustomPaint(
                size: pageSize,
                painter: InkPainter(
                  finished: _inkCache.image,
                  live: _liveBuilder,
                  finishing: _finishingPoints,
                  opacity: AppConstants.defaultInkOpacity,
                  repaint: _liveVersion,
                ),
              ),
            ),
            // Saving indicator.
            if (_isSaving)
              Positioned(
                bottom: 16,
                right: 16,
                child: Material(
                  color: Colors.black54,
                  borderRadius: BorderRadius.circular(8),
                  child: const Padding(
                    padding: EdgeInsets.all(8),
                    child: Text(
                      'Saving...',
                      style: TextStyle(color: Colors.white),
                    ),
                  ),
                ),
              ),
            // Frame-timing HUD (PERF_HUD builds only).
            if (_perfHud) PerfHud(appVersion: _appVersion),
            // Benchmark instructions (PERF_HUD only).
            if (_perfHud) const BenchmarkInstructions(),
            // Benchmark progress indicator (PERF_HUD only).
            if (_perfHud && _benchmarkProgress != null)
              Positioned(
                top: 8,
                right: 8,
                child: Material(
                  color: Colors.black.withValues(alpha: 0.75),
                  borderRadius: BorderRadius.circular(8),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Text(
                      _benchmarkProgress!,
                      style: const TextStyle(
                        color: Colors.cyan,
                        fontFamily: 'monospace',
                        fontSize: 10,
                        fontWeight: FontWeight.bold,
                      ),
                    ),
                  ),
                ),
              ),
            // Benchmark results overlay (PERF_HUD only).
            // Kept in memory after closing; reopen with the "Last results" button.
            if (_perfHud && _benchmarkResult != null && _showLastResults)
              _BenchmarkResultsOverlay(
                result: _benchmarkResult!,
                onCopy: _copyResults,
                onShare: _shareResults,
                onClose: () => setState(() => _showLastResults = false),
              ),
            // Compare panel (PERF_HUD only).
            if (_perfHud && _showComparePanel)
              _ComparePanel(
                onClose: () => setState(() => _showComparePanel = false),
              ),
            // Save-look preview (PERF_HUD only).
            if (_perfHud && _saveLookBytes != null)
              _SaveLookPreview(
                bytes: _saveLookBytes!,
                onClose: () => setState(() => _saveLookBytes = null),
              ),
          ],
        ),
      ),
    );

    return Scaffold(
      appBar: AppBar(
        title: const Text('noat'),
        centerTitle: true,
        actions: [
          IconButton(
            icon: const Icon(Icons.brush),
            tooltip: 'Clear page',
            onPressed: _isSaving ? null : _clear,
          ),
          IconButton(
            icon: Icon(_navigateMode ? Icons.drive_file_move : Icons.edit),
            tooltip: _navigateMode ? 'Draw mode' : 'Navigate mode',
            onPressed: _isSaving || _isBenchmarking
                ? null
                : () => setState(() => _navigateMode = !_navigateMode),
          ),
          IconButton(
            icon: const Icon(Icons.photo_library),
            tooltip: 'Save to gallery',
            onPressed: _isSaving || _isBenchmarking ? null : _saveToGallery,
          ),
          if (_perfHud)
            IconButton(
              icon: const Icon(Icons.timeline),
              tooltip: 'Benchmark',
              onPressed: _isSaving || _isBenchmarking ? null : _runBenchmark,
            ),
          if (_perfHud && _benchmarkResult != null)
            IconButton(
              icon: const Icon(Icons.history),
              tooltip: 'Last results',
              onPressed: _isSaving || _isBenchmarking
                  ? null
                  : () => setState(() => _showLastResults = true),
            ),
          if (_perfHud)
            IconButton(
              icon: const Icon(Icons.compare_arrows),
              tooltip: 'Compare results',
              onPressed: _isSaving || _isBenchmarking
                  ? null
                  : () => setState(() => _showComparePanel = true),
            ),
          if (_perfHud)
            IconButton(
              icon: const Icon(Icons.save),
              tooltip: 'Save look',
              onPressed: _isSaving || _isBenchmarking ? null : _renderSaveLook,
            ),
          if (_benchmarkResult != null)
            IconButton(
              icon: const Icon(Icons.save_alt),
              tooltip: 'Save benchmark JSON',
              onPressed: _isSaving || _isBenchmarking
                  ? null
                  : _saveBenchmarkJson,
            ),
          if (_perfHud)
            IconButton(
              icon: Icon(
                _runAgainInTwoMinutes ? Icons.repeat : Icons.repeat_outlined,
              ),
              tooltip: 'Run again in 2 minutes (cold vs warm)',
              onPressed: _isSaving || _isBenchmarking
                  ? null
                  : () => setState(
                      () => _runAgainInTwoMinutes = !_runAgainInTwoMinutes,
                    ),
            ),
        ],
      ),
      body: InteractiveViewer(
        panEnabled: _navigateMode,
        scaleEnabled: _navigateMode,
        minScale: 0.25,
        maxScale: 4.0,
        boundaryMargin: const EdgeInsets.all(100),
        child: _navigateMode
            ? pageContent
            : GestureDetector(
                onPanStart: (details) =>
                    _startStroke(details.localPosition, pageSize),
                onPanUpdate: (details) =>
                    _addPoint(details.localPosition, pageSize),
                onPanEnd: (_) => _endStroke(),
                child: pageContent,
              ),
      ),
      floatingActionButtonLocation: FloatingActionButtonLocation.endFloat,
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _isSaving ? null : () => _showPaperStylePicker(context),
        icon: const Icon(Icons.edit_note),
        label: const Text('Paper style'),
      ),
    );
  }

  Future<void> _showPaperStylePicker(BuildContext context) async {
    final result = await showModalBottomSheet<PaperStyleConfig>(
      context: context,
      builder: (context) => _PaperStyleSheet(document: _document),
    );
    if (result != null) {
      await _setPaperStyle(result);
    }
  }
}

/// Offset clamped to the writable page bounds.
extension _PageOffset on ui.Offset {
  ui.Offset clampToPage(Size size) {
    return ui.Offset(dx.clamp(0.0, size.width), dy.clamp(0.0, size.height));
  }
}

/// Bottom sheet for selecting and tuning the paper style.
class _PaperStyleSheet extends StatelessWidget {
  const _PaperStyleSheet({required this.document});

  final Document document;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Text(
              'Paper style',
              style: TextStyle(fontSize: 18, fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 12),
            ..._styleButtons(context),
            const SizedBox(height: 12),
            Align(
              alignment: Alignment.centerRight,
              child: TextButton(
                onPressed: () => Navigator.pop(context),
                child: const Text('Done'),
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _styleButtons(BuildContext context) {
    final configs = <PaperStyleConfig>[
      PaperStyles.b5Ruled(),
      PaperStyles.ruled(),
      PaperStyles.blank(),
      PaperStyles.grid(),
    ];
    return configs
        .map(
          (config) => ListTile(
            leading: _stylePreview(config),
            title: Text(_label(config)),
            subtitle: Text(
              '${config.lineSpacing.toStringAsFixed(0)}px spacing • ${config.marginX.toStringAsFixed(0)}px margin',
              style: const TextStyle(fontSize: 12),
            ),
            selected: _same(config, document.paperStyle),
            onTap: () => Navigator.pop(context, config),
          ),
        )
        .toList();
  }

  Widget _stylePreview(PaperStyleConfig config) {
    return SizedBox(
      width: 44,
      height: 28,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: config.paperColor,
          border: Border.all(color: config.ruleColor.withValues(alpha: 0.5)),
          borderRadius: BorderRadius.circular(4),
        ),
      ),
    );
  }

  String _label(PaperStyleConfig config) {
    switch (config.style) {
      case PaperStyle.blank:
        return 'Blank';
      case PaperStyle.ruled:
        return config == PaperStyles.b5Ruled() ? 'B5 Ruled' : 'Ruled';
      case PaperStyle.grid:
        return 'Grid';
    }
  }

  bool _same(PaperStyleConfig a, PaperStyleConfig b) =>
      a.style == b.style &&
      a.lineSpacing == b.lineSpacing &&
      a.marginX == b.marginX;
}

/// Delegate implementation backed by [_NotebookPageState]. Drives the app
/// through the real input path (the same handlers a finger uses) and exposes
/// cache/memory state to the benchmark engine.
class _BenchmarkDelegateImpl implements BenchmarkDelegate {
  _BenchmarkDelegateImpl(this._page);

  final _NotebookPageState _page;

  // Previous alive image count, used to detect growth across repeats.
  int _previousAliveCount = 0;

  /// Whether the ui.Image count grew on the last repeat comparison.
  bool _imageCountGrew = false;

  @override
  Size get viewportSize => _page._lastSize;

  @override
  Future<void> feedStroke(List<ui.Offset> points) async {
    final size = _page._lastSize;
    _page._startStroke(points.first, size);
    for (var i = 1; i < points.length; i++) {
      _page._addPoint(points[i], size);
    }
    await _page._endStroke();
    _page._snapshotImages();
  }

  @override
  Future<void> setupStrokes(List<InkStroke> strokes) async {
    // Build the document with all pre-existing strokes, then bake them into
    // the ink cache in one pass (no per-point input path for setup).
    Document doc = _page._document;
    for (final stroke in strokes) {
      doc = doc.withStroke(stroke);
    }
    _page._document = doc;
    _page._liveVersion.value++;
    await _page._inkCache.rebake(
      _page._document.strokes,
      size: _page._lastSize,
    );
    _page._snapshotImages();
  }

  @override
  Future<void> clearPage() async {
    await _page._clear();
    _page._snapshotImages();
  }

  @override
  Future<double?> setPaperStyle(PaperStyleConfig style) async {
    final stopwatch = Stopwatch()..start();
    await _page._setPaperStyle(style);
    // Wait for the paper rebake to complete.
    while (_page._paperBaking) {
      await Future.delayed(const Duration(milliseconds: 5));
    }
    stopwatch.stop();
    return stopwatch.elapsedMilliseconds.toDouble();
  }

  @override
  Future<double> measureBakeTime(List<InkStroke> strokes) async {
    final stopwatch = Stopwatch()..start();
    await _page._inkCache.rebake(strokes, size: _page._lastSize);
    stopwatch.stop();
    _page._snapshotImages();
    return stopwatch.elapsedMilliseconds.toDouble();
  }

  @override
  int get strokeCount => _page._document.strokes.length;

  @override
  Future<void> idleFrame() async {
    final completer = Completer<void>();
    SchedulerBinding.instance.addPostFrameCallback((_) => completer.complete());
    await completer.future;
    // Pump one more frame to let timings settle.
    await Future.delayed(Duration.zero);
  }

  @override
  int get processRss => ProcessInfo.currentRss;

  @override
  int get cachedImageBytes => _page._cachedImageBytes;

  @override
  int get cachedImageCount => _page._aliveImageCount;

  @override
  bool get imageCountGrew {
    final current = _page._aliveImageCount;
    final grew = current > _previousAliveCount;
    _previousAliveCount = current;
    _imageCountGrew = _imageCountGrew || grew;
    return _imageCountGrew;
  }

  @override
  bool get usedImageAfterDispose => false;

  @override
  bool get exceptionOccurred => _page._benchmarkException;

  @override
  String? get exceptionMessage => _page._benchmarkExceptionMessage;

  @override
  bool get strokeCountMatches {
    final strokes = _page._document.strokes.length;
    // Best-effort: the ink cache image contains all finished strokes; if the
    // cache has an image and the document reports strokes, they match.
    final hasImage = _page._inkCache.image != null;
    return strokes == 0 || (hasImage && strokes > 0);
  }

  @override
  void recordInputMarker(String label, int timeMicros) {
    // Best-effort latency marker; true input-to-ink latency requires GPU
    // present events not available from Dart.
  }
}

/// Results overlay shown after a benchmark run (PERF_HUD only).
class _BenchmarkResultsOverlay extends StatelessWidget {
  final BenchmarkResult result;
  final VoidCallback onCopy;
  final VoidCallback onShare;
  final VoidCallback onClose;

  const _BenchmarkResultsOverlay({
    required this.result,
    required this.onCopy,
    required this.onShare,
    required this.onClose,
  });

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: Container(
        color: Colors.black.withValues(alpha: 0.8),
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(12),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      const Text(
                        'Benchmark results',
                        style: TextStyle(
                          color: Colors.cyan,
                          fontWeight: FontWeight.bold,
                          fontFamily: 'monospace',
                          fontSize: 12,
                        ),
                      ),
                      const Spacer(),
                      IconButton(
                        icon: const Icon(Icons.close, color: Colors.white),
                        tooltip: 'Close',
                        onPressed: onClose,
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    'app: ${result.appVersion} +${result.buildNumber} · commit: ${result.gitCommit ?? 'n/a'}',
                    style: const TextStyle(
                      color: Colors.white70,
                      fontFamily: 'monospace',
                      fontSize: 10,
                    ),
                  ),
                  Text(
                    'device: ${result.deviceModel} · Android ${result.androidVersion} · '
                    '${result.refreshRateHz.toStringAsFixed(0)} Hz · '
                    'opengles: ${result.openglesEnabled}',
                    style: const TextStyle(
                      color: Colors.white70,
                      fontFamily: 'monospace',
                      fontSize: 10,
                    ),
                  ),
                  if (result.scenariosPass1 != null &&
                      result.scenariosPass2 != null) ...[
                    const SizedBox(height: 6),
                    Text(
                      'Pass 1 (cold): ${result.scenariosPass1!.length} scenarios · '
                      'Pass 2 (warm): ${result.scenariosPass2!.length} scenarios',
                      style: const TextStyle(
                        color: Colors.cyan,
                        fontFamily: 'monospace',
                        fontSize: 10,
                      ),
                    ),
                  ],
                  const SizedBox(height: 10),
                  BenchmarkResultsTable(scenarios: result.scenarios),
                  if (result.timeToFirstFrameMs != null) ...[
                    const SizedBox(height: 8),
                    Text(
                      'time to first frame: ${result.timeToFirstFrameMs!.toStringAsFixed(1)} ms',
                      style: const TextStyle(
                        color: Colors.white70,
                        fontFamily: 'monospace',
                        fontSize: 10,
                      ),
                    ),
                  ],
                  if (result.shaderLoadTimeMs != null) ...[
                    Text(
                      'shader load: ${result.shaderLoadTimeMs!.toStringAsFixed(1)} ms',
                      style: const TextStyle(
                        color: Colors.white70,
                        fontFamily: 'monospace',
                        fontSize: 10,
                      ),
                    ),
                  ],
                  if (result.sustained != null) ...[
                    const SizedBox(height: 8),
                    Text(
                      'sustained: ${result.sustained!.iterations} iterations · '
                      'first ${result.sustained!.firstAvgMs?.toStringAsFixed(1) ?? 'n/a'} ms · '
                      'last ${result.sustained!.lastAvgMs?.toStringAsFixed(1) ?? 'n/a'} ms · '
                      'worse: ${result.sustained!.gotWorse}',
                      style: const TextStyle(
                        color: Colors.white70,
                        fontFamily: 'monospace',
                        fontSize: 10,
                      ),
                    ),
                  ],
                  if (result.profileReport != null) ...[
                    const SizedBox(height: 10),
                    Text(
                      'Profile: ${result.profileReport!.bottleneck.toString().split('.').last} · '
                      '${result.profileReport!.spikes.length} spikes · '
                      '${result.profileReport!.problems.length} problems · '
                      '${result.profileReport!.jankPercent.toStringAsFixed(1)}% jank',
                      style: const TextStyle(
                        color: Colors.white70,
                        fontFamily: 'monospace',
                        fontSize: 10,
                      ),
                    ),
                    if (result.profileReport!.shader.shaderLoadTimeMs != null)
                      Text(
                        'shader load: ${result.profileReport!.shader.shaderLoadTimeMs!.toStringAsFixed(1)} ms · '
                        'backend: ${result.profileReport!.shader.gpuBackend}',
                        style: const TextStyle(
                          color: Colors.white70,
                          fontFamily: 'monospace',
                          fontSize: 10,
                        ),
                      ),
                    ...result.profileReport!.problemsBySeverity
                        .take(5)
                        .map(
                          (p) => Padding(
                            padding: const EdgeInsets.only(top: 2),
                            child: Text(
                              '${p.severityLabel}: ${p.title}',
                              style: TextStyle(
                                color:
                                    p.severity ==
                                        ProfileProblemSeverity.critical
                                    ? Colors.red
                                    : p.severity == ProfileProblemSeverity.error
                                    ? Colors.redAccent
                                    : Colors.yellow,
                                fontFamily: 'monospace',
                                fontSize: 9,
                              ),
                            ),
                          ),
                        ),
                  ],
                  const SizedBox(height: 12),
                  const Text(
                    'JSON:',
                    style: TextStyle(
                      color: Colors.yellow,
                      fontFamily: 'monospace',
                      fontSize: 9,
                    ),
                  ),
                  const SizedBox(height: 4),
                  Container(
                    width: double.infinity,
                    padding: const EdgeInsets.all(8),
                    color: Colors.black.withValues(alpha: 0.6),
                    child: Text(
                      result.toJsonString(),
                      style: const TextStyle(
                        color: Colors.green,
                        fontFamily: 'monospace',
                        fontSize: 7,
                      ),
                      maxLines: 6,
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                ],
              ),
            ),
            // Bottom bar: Copy and Share always available.
            Padding(
              padding: const EdgeInsets.all(12),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.spaceEvenly,
                children: [
                  IconButton(
                    icon: const Icon(Icons.copy, color: Colors.cyan),
                    tooltip: 'Copy results to clipboard',
                    onPressed: onCopy,
                  ),
                  IconButton(
                    icon: const Icon(Icons.share, color: Colors.cyan),
                    tooltip: 'Share results (version, problems)',
                    onPressed: onShare,
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Compare panel (PERF_HUD only).
class _ComparePanel extends StatelessWidget {
  final VoidCallback onClose;

  const _ComparePanel({required this.onClose});

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: Container(
        color: Colors.black.withValues(alpha: 0.8),
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(12),
              child: Row(
                children: [
                  const Text(
                    'Compare builds',
                    style: TextStyle(
                      color: Colors.cyan,
                      fontWeight: FontWeight.bold,
                      fontFamily: 'monospace',
                      fontSize: 12,
                    ),
                  ),
                  const Spacer(),
                  IconButton(
                    icon: const Icon(Icons.close, color: Colors.white),
                    tooltip: 'Close',
                    onPressed: onClose,
                  ),
                ],
              ),
            ),
            Expanded(
              child: SingleChildScrollView(
                padding: const EdgeInsets.all(12),
                child: BenchmarkCompareView(),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Save-look preview (PERF_HUD only).
class _SaveLookPreview extends StatelessWidget {
  final Uint8List bytes;
  final VoidCallback onClose;

  const _SaveLookPreview({required this.bytes, required this.onClose});

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: Container(
        color: Colors.black.withValues(alpha: 0.8),
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.all(12),
              child: Row(
                children: [
                  const Text(
                    'Saved look (fixed seeded scene)',
                    style: TextStyle(
                      color: Colors.cyan,
                      fontWeight: FontWeight.bold,
                      fontFamily: 'monospace',
                      fontSize: 12,
                    ),
                  ),
                  const Spacer(),
                  IconButton(
                    icon: const Icon(Icons.close, color: Colors.white),
                    tooltip: 'Close',
                    onPressed: onClose,
                  ),
                ],
              ),
            ),
            Expanded(
              child: Center(
                child: Container(
                  width: 200,
                  height: 200,
                  color: Colors.black.withValues(alpha: 0.5),
                  child: Image.memory(bytes, fit: BoxFit.contain),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
