import 'dart:async';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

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

  final PaperShader _paperShader = PaperShader();
  final DocumentStore _store = DocumentStore();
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

  @override
  void initState() {
    super.initState();
    _paperCache = PaperCache(shader: _paperShader);
    _load();
    _paperShader.load().then((_) {
      if (mounted) {
        setState(() {}); // Repaint with the GPU paper once the shader is ready.
      }
    });
  }

  @override
  void dispose() {
    _liveVersion.dispose();
    _inkCache.dispose();
    _paperCache.dispose();
    _paperShader.shader?.dispose();
    super.dispose();
  }

  /// Loads the persisted document, if any.
  Future<void> _load() async {
    try {
      final loaded = await _store.load();
      if (loaded != null) {
        setState(() => _document = loaded);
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

  /// Persists the current document.
  ///
  /// JSON encoding runs on a background isolate so the UI thread is not blocked
  /// while encoding a large document.
  Future<void> _persist() async {
    if (_isSaving) {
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
    }
  }

  /// Replays a fixed, seeded set of strokes so frame timings can be compared
  /// across runs: empty page, 100 points, 500 points, one very long stroke.
  ///
  /// Only meaningful on a real device with `--dart-define=PERF_HUD=true`.
  Future<void> _runBenchmark() async {
    if (_isBenchmarking) {
      return;
    }
    setState(() => _isBenchmarking = true);
    final size = _lastSize;
    final random = Random(42); // fixed seed for reproducible replays

    Future<void> waitFrame() =>
        Future.delayed(const Duration(milliseconds: 400));

    Future<void> replayStroke(
      int pointCount,
      Offset origin,
      double stepX,
      double jitterY,
    ) async {
      _startStroke(origin, size);
      for (var i = 0; i < pointCount; i++) {
        _addPoint(
          Offset(
            origin.dx + i * stepX,
            origin.dy + (random.nextDouble() - 0.5) * jitterY,
          ),
          size,
        );
      }
      await _endStroke();
      await waitFrame();
    }

    try {
      // Empty page: settle with no strokes.
      await waitFrame();

      // 100-point stroke.
      await replayStroke(100, const Offset(50, 300), 2.0, 5.0);

      // 500-point stroke.
      await replayStroke(500, const Offset(50, 400), 1.0, 3.0);

      // One very long stroke (2000 points).
      await replayStroke(2000, const Offset(50, 500), 0.5, 2.0);
    } finally {
      if (mounted) {
        setState(() => _isBenchmarking = false);
      }
    }
  }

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

  void _clear() {
    _liveBuilder.reset();
    _finishingPoints = null;
    _finishingToken = 0;
    _inkCacheSize = null;
    _liveVersion.value++;
    _inkCache.clear();
    setState(() {
      _document = _document.cleared();
    });
    _persist();
  }

  void _setPaperStyle(PaperStyleConfig style) {
    // Do NOT clear the ink cache here: finished ink is drawn on top of the
    // paper and its pixels are independent of the paper base. Clearing it made
    // every existing stroke invisible until the next stroke ended. Only the
    // paper cache must be rebaked under the new style.
    _paperCache.clear(); // paper must be rebaked under the new style
    setState(() {
      _document = _document.copyWith(paperStyle: style);
    });
    _persist();
  }

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.sizeOf(context);
    _lastSize = size;

    // Rebind the ink cache when the viewport size changes (rotation/resize)
    // instead of stretching a stale baked image. A full rebake is forced at
    // the new logical size.
    if (_inkCache.image != null &&
        _inkCacheSize != null &&
        _inkCacheSize != size &&
        !_inkRebaking) {
      _inkRebaking = true;
      _inkCache.rebake(_document.strokes, size: size).then((_) {
        if (mounted) {
          setState(() {
            _inkRebaking = false;
            _inkCacheSize = size;
          });
        }
      });
    }

    // Bake the paper shader to an image once it is ready; rebakes only when
    // style/viewport change. The shader does not re-run every frame.
    if (_paperShader.isReady && _paperCache.image == null && !_paperBaking) {
      _paperBaking = true;
      _paperCache
          .rebake(_document.paperStyle, size)
          .then((_) => setState(() => _paperBaking = false));
    }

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
          if (_perfHud)
            IconButton(
              icon: const Icon(Icons.timeline),
              tooltip: 'Benchmark',
              onPressed: _isSaving || _isBenchmarking ? null : _runBenchmark,
            ),
        ],
      ),
      body: GestureDetector(
        onPanStart: (details) => _startStroke(details.localPosition, size),
        onPanUpdate: (details) => _addPoint(details.localPosition, size),
        onPanEnd: (_) => _endStroke(),
        child: Stack(
          children: [
            // GPU paper surface (cached behind its own repaint boundary).
            RepaintBoundary(
              child: CustomPaint(
                size: size,
                painter: PaperPainter(
                  cache: _paperCache,
                  shader: _paperShader,
                  style: _document.paperStyle,
                  viewport: size,
                ),
              ),
            ),
            // Ink layer: finished strokes cached as a single image; only the
            // live stroke is re-issued per pointer move. The painter repaints
            // via [repaint] when [_liveVersion] changes, without rebuilding
            // the widget tree per move.
            RepaintBoundary(
              child: CustomPaint(
                size: size,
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
            if (_perfHud) const PerfHud(),
          ],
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
      _setPaperStyle(result);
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
