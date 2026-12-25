import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../core/constants.dart';
import 'ink_shader.dart';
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
/// anti-aliased edges. This replaces [MaskFilter.blur].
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

  /// When greater than zero, the finished ink image is drawn with a soft
  /// blurred "diffuser" glow beneath the sharp strokes, spreading the ink
  /// for a softer, diffused look.
  final double diffuserSigma;

  /// The GPU ink fragment shader, if any. When set and ready, live and
  /// finishing strokes are drawn through [ink.frag] so the ink color is
  /// modulated with paper-fiber noise on the GPU instead of a flat color.
  final InkShader? inkShader;

  InkPainter({
    this.finished,
    required this.live,
    this.finishing,
    this.opacity = 0.9,
    this.diffuserSigma = 0.0,
    this.inkShader,
    super.repaint,
  });

  @override
  void paint(ui.Canvas canvas, ui.Size size) {
    // Finished strokes: a single image draw, no per-stroke GPU work. The image
    // was baked at the device pixel ratio, so draw it back down to the logical
    // viewport size. When [diffuserSigma] is set, a blurred diffuser glow is
    // drawn beneath the sharp ink to soften and spread the strokes.
    if (finished != null) {
      final src = Rect.fromLTWH(
        0,
        0,
        finished!.width.toDouble(),
        finished!.height.toDouble(),
      );
      final dst = Offset.zero & size;
      if (diffuserSigma > 0) {
        canvas.drawImageRect(
          finished!,
          src,
          dst,
          Paint()
            ..maskFilter = MaskFilter.blur(BlurStyle.normal, diffuserSigma)
            ..color = Colors.white.withValues(alpha: 0.5)
            ..blendMode = BlendMode.srcOver,
        );
      }
      canvas.drawImageRect(finished!, src, dst, Paint());
    }

    // Live stroke: GPU-powered via drawVertices. When [inkShader] is ready the
    // stroke is drawn through the ink fragment shader (color + paper-fiber
    // grain on the GPU); otherwise it falls back to a flat vertex-colored draw.
    if (live.pointCount >= 2) {
      for (final vertices in live.build()) {
        canvas.drawVertices(
          vertices,
          BlendMode.srcOver,
          _verticesPaint(opacity, size),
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
        canvas.drawVertices(
          v,
          BlendMode.srcOver,
          _verticesPaint(opacity, size),
        );
        v.dispose();
      }
    }
  }

  Paint _paint(double opacity) => Paint()
    ..color = Colors.white
    ..blendMode = BlendMode.srcOver;

  /// Paint for a stroke draw call. Uses the GPU ink shader when available,
  /// falling back to a flat color so the painter still works without a shader.
  Paint _verticesPaint(double opacity, ui.Size viewport) {
    final shader = inkShader;
    if (shader != null && shader.isReady) {
      shader.applyUniforms(AppConstants.defaultInkColor, opacity, viewport);
      return Paint()..shader = shader.shader;
    }
    return _paint(opacity);
  }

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
      old.opacity != opacity ||
      old.diffuserSigma != diffuserSigma ||
      old.inkShader != inkShader;
}
