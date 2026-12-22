import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../core/constants.dart';

/// Renders handwritten ink strokes.
///
/// Finished strokes are supplied as a pre-baked [finished] image and drawn
/// once per frame; old strokes are never re-issued to the GPU. The live
/// [current] stroke is rendered with [Canvas.drawVertices], which sends
/// triangulated stroke geometry to the GPU for rasterization instead of
/// issuing per-point CPU draw calls. Only the live stroke is re-triangulated
/// per pointer move; finished strokes are never redrawn per move.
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

    // Live stroke: GPU-powered via drawVertices. No per-point CPU draw calls,
    // no MaskFilter.blur, no full-line redraw. Only the live stroke geometry
    // is re-triangulated per pointer move.
    if (current.length < 2) {
      return;
    }
    final width = AppConstants.defaultInkWidth;
    final glowWidth = width + 2.0;

    // Glow pass: wider, softer stroke underneath.
    _drawStrokeVertices(
      canvas,
      current,
      glowWidth,
      const Color(0xFF1A2E4A).withValues(alpha: opacity * 0.22),
    );

    // Main stroke pass.
    _drawStrokeVertices(
      canvas,
      current,
      width,
      const Color(0xFF1A2E4A).withValues(alpha: opacity),
    );
  }

  /// Triangulates [points] into a triangle strip and draws it with [color]
  /// using [Canvas.drawVertices]. Each point becomes two vertices (left and
  /// right edge of the stroke); the strip follows the centerline so the GPU
  /// rasterizes the whole stroke in a single draw call.
  void _drawStrokeVertices(
    ui.Canvas canvas,
    List<ui.Offset> points,
    double width,
    Color color,
  ) {
    final half = width / 2.0;
    final count = points.length;

    // Per-point edge normals (perpendicular to the local centerline direction).
    final normals = List<ui.Offset>.filled(count, ui.Offset.zero);
    for (var i = 0; i < count; i++) {
      ui.Offset dir;
      if (i == 0) {
        final d = points[1] - points[0];
        final dist = d.distance;
        dir = dist > 0 ? ui.Offset(d.dx / dist, d.dy / dist) : ui.Offset.zero;
      } else if (i == count - 1) {
        final d = points[count - 1] - points[count - 2];
        final dist = d.distance;
        dir = dist > 0 ? ui.Offset(d.dx / dist, d.dy / dist) : ui.Offset.zero;
      } else {
        final d1 = points[i] - points[i - 1];
        final d2 = points[i + 1] - points[i];
        final dist1 = d1.distance;
        final dist2 = d2.distance;
        final n1 = dist1 > 0
            ? ui.Offset(d1.dx / dist1, d1.dy / dist1)
            : ui.Offset.zero;
        final n2 = dist2 > 0
            ? ui.Offset(d2.dx / dist2, d2.dy / dist2)
            : ui.Offset.zero;
        dir = n1 + n2;
        final dirDist = dir.distance;
        dir = dirDist > 0 ? ui.Offset(dir.dx / dirDist, dir.dy / dirDist) : n1;
      }
      normals[i] = ui.Offset(-dir.dy, dir.dx);
    }

    // Triangle strip: L0, R0, L1, R1, ... => triangles (0,1,2),(1,2,3),...
    final positionCoordinates = <ui.Offset>[];
    for (var i = 0; i < count; i++) {
      final p = points[i];
      final n = normals[i];
      positionCoordinates.add(p - n * half);
      positionCoordinates.add(p + n * half);
    }

    final strokeVertices = ui.Vertices(
      ui.VertexMode.triangleStrip,
      positionCoordinates,
    );

    final paint = Paint()
      ..color = color
      ..blendMode = BlendMode.srcOver;
    canvas.drawVertices(strokeVertices, BlendMode.srcOver, paint);
  }

  @override
  bool shouldRepaint(covariant InkPainter old) =>
      old.version != version ||
      old.finished != finished ||
      old.opacity != opacity;
}
