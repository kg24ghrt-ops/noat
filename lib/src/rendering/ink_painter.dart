import 'dart:ui';

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/document.dart';

/// Renders handwritten ink strokes.
///
/// Strokes are drawn with a subtle glow underneath the main ink line for a
/// natural pen-on-paper look.
class InkPainter extends CustomPainter {
  final List<InkStroke> strokes;
  final InkStroke? current;
  final double opacity;

  InkPainter({required this.strokes, this.current, this.opacity = 0.9});

  @override
  void paint(Canvas canvas, Size size) {
    final ink = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..blendMode = BlendMode.srcOver;

    final glow = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity * 0.22)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4)
      ..blendMode = BlendMode.srcOver;

    void drawStroke(List<Offset> points, double width, Color color) {
      if (points.length < 2) {
        return;
      }
      final strokePaint = ink
        ..color = color.withValues(alpha: opacity)
        ..strokeWidth = width;
      final glowPaint = glow
        ..color = color.withValues(alpha: opacity * 0.22)
        ..strokeWidth = width + 2;
      canvas.drawPoints(PointMode.polygon, points, glowPaint);
      canvas.drawPoints(PointMode.polygon, points, strokePaint);
    }

    for (final stroke in strokes) {
      drawStroke(stroke.points, stroke.width, stroke.color);
    }
    if (current != null) {
      drawStroke(current!.points, current!.width, current!.color);
    }
  }

  @override
  bool shouldRepaint(covariant InkPainter old) =>
      old.strokes != strokes ||
      old.current != current ||
      old.opacity != opacity;
}
