import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../core/constants.dart';
import 'stroke_builder.dart';

/// Renders handwritten ink strokes.
///
/// Finished strokes are supplied as a pre-baked [finished] image and drawn once
/// per frame; old strokes are never re-issued to the GPU. The live stroke is
/// rendered by an incremental [StrokeBuilder] whose geometry is packaged into
/// [ui.Vertices] with [Canvas.drawVertices] — each frame builds a fresh
/// [ui.Vertices] from the growable buffers (no per-point CPU triangulation) and
/// disposes it immediately after use.
///
/// Each point is three vertices (left edge, center, right edge) with per-vertex
/// alpha — zero on the edges, full in the center — so the GPU interpolates soft
/// anti-aliased edges.
///
/// While a finished stroke is being baked into the cache, its points are kept
/// in [finishing] and still drawn, so there is no gap or flicker when the stroke
/// ends. [finishing] is removed once the baked image is installed.
///
/// The [repaint] Listenable drives repaints (typically a ValueNotifier that
/// changes on pointer move), avoiding widget-tree rebuilds per move.
class InkPainter extends CustomPainter {
  /// Pre-baked image of finished strokes, or null if none.
  final ui.Image? finished;

  /// Incremental builder for the live stroke (mutated in place; [repaint]
  /// drives repaints).
  final StrokeBuilder live;

  /// The just-ended stroke's points, still drawn while its bake is in flight,
  /// or null when none is finishing.
  final List<ui.Offset>? finishing;

  final double opacity;

  InkPainter({
    this.finished,
    required this.live,
    this.finishing,
    this.opacity = 0.9,
    super.repaint,
  });

  @override
  void paint(ui.Canvas canvas, ui.Size size) {
    // Finished strokes: a single image draw, no per-stroke GPU work. The image
    // was baked at the device pixel ratio, so draw it back down to the logical
    // viewport size.
    if (finished != null) {
      // The cache is baked at physical resolution (page size x effective DPR),
      // so paint it scaled back down to the logical page. Drawn 1:1 at physical
      // scale, every finished stroke landed shifted right and down of where it
      // was drawn, so finished strokes jumped when a stroke ended.
      canvas.drawImageRect(
        finished!,
        Rect.fromLTWH(
          0,
          0,
          finished!.width.toDouble(),
          finished!.height.toDouble(),
        ),
        Offset.zero & size,
        Paint(),
      );
    }

    // Live stroke: GPU-powered via drawVertices. A single drawVertices call per
    // chunk (from [StrokeBuilder.build]) uses per-vertex alpha for soft edges.
    // Per-frame work is O(chunks), not O(segments), so cost does not grow with
    // stroke length.
    if (live.pointCount >= 2) {
      for (final vertices in live.build()) {
        canvas.drawVertices(
          vertices,
          BlendMode.srcOver,
          _verticesPaint(opacity),
        );
        vertices.dispose();
      }
    }

    // Finishing stroke: still drawn while its bake is in flight so there is no
    // visible gap when a stroke ends.
    final finishing = this.finishing;
    if (finishing != null && finishing.length >= 2) {
      final vertices = _buildVertices(finishing, opacity);
      for (final v in vertices) {
        canvas.drawVertices(v, BlendMode.srcOver, _verticesPaint(opacity));
        v.dispose();
      }
    }
  }

  Paint _paint(double opacity) => Paint()
    ..color = Colors.white
    ..blendMode = BlendMode.srcOver;

  /// Paint for the flat-color draw call. The vertex path encodes soft anti-aliased
  /// edges in per-vertex alpha, so no fragment shader is needed.
  Paint _verticesPaint(double opacity) => _paint(opacity);

  List<ui.Vertices> _buildVertices(List<ui.Offset> points, double opacity) {
    final builder = StrokeBuilder(
      width: AppConstants.defaultInkWidth,
      color: AppConstants.defaultInkColor,
      opacity: opacity,
    );
    for (final point in points) {
      builder.addPoint(point);
    }
    return builder.build();
  }

  @override
  bool shouldRepaint(covariant InkPainter old) =>
      old.finished != finished ||
      old.finishing != finishing ||
      old.opacity != opacity;
}
