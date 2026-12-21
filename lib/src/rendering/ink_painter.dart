import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../core/constants.dart';

/// Renders handwritten ink strokes.
///
/// Strokes are drawn with a subtle glow underneath the main ink line for a
/// natural pen-on-paper look. [finished] is an optional pre-baked image of all
/// finished strokes; when present it is drawn once and the old strokes are not
/// re-issued to the GPU. [current] is the single live stroke being drawn.
class InkPainter extends CustomPainter {
  /// Pre-baked image of finished strokes, or null if none.
  final ui.Image? finished;

  /// Live stroke points being drawn right now (mutated in place; [version]
  /// drives repaints).
  final List<ui.Offset> current;

  final double opacity;

  /// Monotonically increasing repaint token; changes whenever [current] is
  /// mutated so the ink layer repaints without copying the points list.
  final int version;

  InkPainter({
    this.finished,
    required this.current,
    this.opacity = 0.9,
    this.version = 0,
  });

  @override
  void paint(ui.Canvas canvas, ui.Size size) {
    // Finished strokes: a single image draw, no per-stroke GPU work.
    if (finished != null) {
      canvas.drawImage(finished!, ui.Offset.zero, Paint());
    }

    // Live stroke: only one stroke, drawn every frame while the finger moves.
    if (current.length < 2) {
      return;
    }
    final ink = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..blendMode = BlendMode.srcOver
      ..strokeWidth = AppConstants.defaultInkWidth;
    final glow = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity * 0.22)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4)
      ..blendMode = BlendMode.srcOver
      ..strokeWidth = AppConstants.defaultInkWidth + 2;

    canvas.drawPoints(ui.PointMode.polygon, current, glow);
    canvas.drawPoints(ui.PointMode.polygon, current, ink);
  }

  @override
  bool shouldRepaint(covariant InkPainter old) =>
      old.version != version ||
      old.finished != finished ||
      old.opacity != opacity;
}
