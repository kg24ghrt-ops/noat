import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter/scheduler.dart';

import '../core/constants.dart';
import '../features/notebook/document.dart';
import 'ink_painter.dart';
import 'ink_shader.dart';
import 'stroke_builder.dart';

/// Image-backed cache of finished ink strokes.
///
/// Finished strokes are baked into a single [ui.Image] once, when a stroke
/// ends or the page is cleared. While drawing, only the cached image is drawn
/// once plus the single live stroke, so old strokes are never redrawn per
/// pointer move.
///
/// Baking is double-buffered: the new image is fully built before it is
/// swapped in, and the previous image is only disposed after the next frame has
/// been painted, so the finished strokes never disappear mid-bake (no flicker).
/// Every bake carries a monotonically increasing token; if a clear, a style
/// change, or a newer bake happens while a bake is in flight, the freshly built
/// image is disposed and discarded.
class InkCache {
  ui.Image? _image;
  int _token = 0;
  int _bakedCount = 0; // number of leading strokes baked into [_image]
  Size? _bakedSize; // logical size [_image] was last baked at

  final List<ui.Image> _pendingDispose = <ui.Image>[];
  bool _disposeScheduled = false;

  /// The cached image of all finished strokes, or null if empty.
  ui.Image? get image => _image;

  /// Whether the cache holds no finished strokes.
  bool get isEmpty => _image == null;

  /// Paints the cached finished strokes over the whole viewport.
  ///
  /// The image is baked at the device pixel ratio, so it is drawn back down to
  /// the logical [size] with [Canvas.drawImageRect].
  void paint(ui.Canvas canvas, ui.Size size) {
    final image = _image;
    if (image == null) {
      return;
    }
    canvas.drawImageRect(
      image,
      Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
      Offset.zero & size,
      Paint(),
    );
  }

  /// Rebuilds the cache from [strokes]. Expensive; call only when the finished
  /// set changes (stroke end or clear), not on every pointer move.
  ///
  /// Only strokes that are not already baked into the cached image are drawn;
  /// they are composited on top of the existing image rather than redrawing
  /// every stroke again.
  ///
  /// When [inkShader] is provided, every stroke is baked through the same GPU
  /// fragment shader used for live/finishing strokes (via [drawInkSegment]) so
  /// the finished image matches the live and finishing ink exactly.
  Future<void> rebake(
    List<InkStroke> strokes, {
    required ui.Size size,
    double opacity = 0.9,
    InkShader? inkShader,
  }) async {
    final width = size.width.toInt();
    final height = size.height.toInt();
    if (width <= 0 || height <= 0) {
      return;
    }

    // Already fully baked at this size: nothing to do.
    if (_image != null &&
        strokes.isNotEmpty &&
        _bakedCount == strokes.length &&
        _bakedSize == size) {
      return;
    }

    final token = ++_token;

    // ignore: deprecated_member_use
    final dpr = ui.window.devicePixelRatio.clamp(1.0, 4.0);
    final renderWidth = (width * dpr).round();
    final renderHeight = (height * dpr).round();
    if (renderWidth <= 0 || renderHeight <= 0) {
      return;
    }

    final sx = renderWidth / width;
    final sy = renderHeight / height;

    ui.Image? fresh;

    if (strokes.isEmpty) {
      // Nothing to bake; the cache becomes empty.
    } else if (_image != null &&
        _bakedCount > 0 &&
        _bakedCount < strokes.length) {
      // Incremental: composite only the not-yet-baked strokes on top of the
      // existing image instead of redrawing every stroke.
      fresh = await _bakeIncremental(
        _image!,
        strokes.sublist(_bakedCount),
        renderWidth,
        renderHeight,
        sx,
        sy,
        opacity,
        inkShader: inkShader,
      );
    } else {
      fresh = await _bakeFull(
        strokes,
        renderWidth,
        renderHeight,
        sx,
        sy,
        opacity,
        inkShader: inkShader,
      );
    }

    // A clear, a style change, or a newer bake happened meanwhile: discard the
    // freshly built image and leave the cache as it was.
    if (token != _token) {
      fresh?.dispose();
      return;
    }

    final old = _image;
    _image = fresh;
    _bakedCount = strokes.length;
    _bakedSize = size;
    if (old != null) {
      _pendingDispose.add(old);
    }
    _scheduleDispose();
  }

  Future<ui.Image> _bakeFull(
    List<InkStroke> strokes,
    int renderWidth,
    int renderHeight,
    double sx,
    double sy,
    double opacity, {
    InkShader? inkShader,
  }) async {
    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder);
    final viewport = Size(renderWidth.toDouble(), renderHeight.toDouble());

    for (final stroke in strokes) {
      if (stroke.points.length < 2) {
        continue;
      }
      final scaled = stroke.points
          .map((p) => ui.Offset(p.dx * sx, p.dy * sy))
          .toList();
      if (inkShader != null && inkShader.isReady) {
        for (var i = 0; i < scaled.length - 1; i++) {
          drawInkSegment(
            canvas,
            scaled[i],
            scaled[i + 1],
            width: stroke.width * sx,
            opacity: opacity,
            viewport: viewport,
            shader: inkShader,
          );
        }
      } else {
        drawStroke(
          canvas,
          scaled,
          width: stroke.width * sx,
          color: AppConstants.defaultInkColor,
          opacity: opacity,
        );
      }
    }

    final picture = recorder.endRecording();
    return await picture.toImage(renderWidth, renderHeight);
  }

  Future<ui.Image> _bakeIncremental(
    ui.Image base,
    List<InkStroke> newStrokes,
    int renderWidth,
    int renderHeight,
    double sx,
    double sy,
    double opacity, {
    InkShader? inkShader,
  }) async {
    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder);
    final viewport = Size(renderWidth.toDouble(), renderHeight.toDouble());

    canvas.drawImage(base, Offset.zero, Paint());

    for (final stroke in newStrokes) {
      if (stroke.points.length < 2) {
        continue;
      }
      final scaled = stroke.points
          .map((p) => ui.Offset(p.dx * sx, p.dy * sy))
          .toList();
      if (inkShader != null && inkShader.isReady) {
        for (var i = 0; i < scaled.length - 1; i++) {
          drawInkSegment(
            canvas,
            scaled[i],
            scaled[i + 1],
            width: stroke.width * sx,
            opacity: opacity,
            viewport: viewport,
            shader: inkShader,
          );
        }
      } else {
        drawStroke(
          canvas,
          scaled,
          width: stroke.width * sx,
          color: AppConstants.defaultInkColor,
          opacity: opacity,
        );
      }
    }

    final picture = recorder.endRecording();
    return await picture.toImage(renderWidth, renderHeight);
  }

  /// Drops the cached image without replacing it. Invalidates any in-flight
  /// bake so its result is discarded.
  void clear() {
    ++_token;
    _bakedCount = 0;
    _bakedSize = null;
    final old = _image;
    _image = null;
    if (old != null) {
      _pendingDispose.add(old);
    }
    _scheduleDispose();
  }

  /// Releases the cached image immediately.
  void dispose() {
    ++_token;
    _bakedCount = 0;
    _bakedSize = null;
    final old = _image;
    _image = null;
    old?.dispose();
    for (final image in _pendingDispose) {
      image.dispose();
    }
    _pendingDispose.clear();
    _disposeScheduled = false;
  }

  void _scheduleDispose() {
    if (_disposeScheduled) {
      return;
    }
    _disposeScheduled = true;
    try {
      SchedulerBinding.instance.addPostFrameCallback((_) => _flushDispose());
    } on Object {
      // No scheduler binding available (e.g. a plain unit test): flush on the
      // next microtask so the old image is still released promptly.
      Future.microtask(_flushDispose);
    }
  }

  void _flushDispose() {
    _disposeScheduled = false;
    for (final image in _pendingDispose) {
      image.dispose();
    }
    _pendingDispose.clear();
  }
}
