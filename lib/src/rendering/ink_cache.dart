import 'dart:ui' as ui;

import '../features/notebook/document.dart';

/// Image-backed cache of finished ink strokes.
///
/// Finished strokes are baked into a single [ui.Image] once, when a stroke
/// ends or the page is cleared. While drawing, only the cached image is drawn
/// once plus the single live stroke, so old strokes are never redrawn per
/// pointer move.
class InkCache {
  ui.Image? _image;

  /// The cached image of all finished strokes, or null if empty.
  ui.Image? get image => _image;

  /// Whether the cache holds no finished strokes.
  bool get isEmpty => _image == null;

  /// Paints the cached finished strokes over the whole viewport.
  void paint(ui.Canvas canvas, ui.Size size) {
    final image = _image;
    if (image == null) {
      return;
    }
    canvas.drawImage(image, ui.Offset.zero, ui.Paint());
  }

  /// Rebuilds the cache from [strokes]. Expensive; call only when the finished
  /// set changes (stroke end or clear), not on every pointer move.
  Future<void> rebake(
    List<InkStroke> strokes, {
    required ui.Size size,
    double opacity = 0.9,
  }) async {
    final old = _image;
    _image = null;
    if (old != null) {
      old.dispose();
    }

    if (strokes.isEmpty) {
      return;
    }

    final width = size.width.toInt();
    final height = size.height.toInt();
    if (width <= 0 || height <= 0) {
      return;
    }

    final recorder = ui.PictureRecorder();
    final canvas = ui.Canvas(recorder);

    final ink = ui.Paint()
      ..strokeCap = ui.StrokeCap.round
      ..strokeJoin = ui.StrokeJoin.round
      ..blendMode = ui.BlendMode.srcOver;
    final glow = ui.Paint()
      ..strokeCap = ui.StrokeCap.round
      ..strokeJoin = ui.StrokeJoin.round
      ..maskFilter = const ui.MaskFilter.blur(ui.BlurStyle.normal, 4)
      ..blendMode = ui.BlendMode.srcOver;

    for (final stroke in strokes) {
      if (stroke.points.length < 2) {
        continue;
      }
      ink
        ..color = stroke.color.withValues(alpha: opacity)
        ..strokeWidth = stroke.width;
      glow
        ..color = stroke.color.withValues(alpha: opacity * 0.22)
        ..strokeWidth = stroke.width + 2;
      canvas.drawPoints(ui.PointMode.polygon, stroke.points, glow);
      canvas.drawPoints(ui.PointMode.polygon, stroke.points, ink);
    }

    final picture = recorder.endRecording();
    final image = await picture.toImage(width, height);
    _image = image;
  }

  /// Drops the cached image without replacing it.
  void clear() {
    final old = _image;
    _image = null;
    old?.dispose();
  }

  /// Releases the cached image.
  void dispose() {
    final old = _image;
    _image = null;
    old?.dispose();
  }
}
