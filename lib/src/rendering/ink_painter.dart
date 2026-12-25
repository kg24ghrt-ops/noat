import 'dart:typed_data';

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

  /// The GPU ink fragment shader, if any. When set and ready, live and
  /// finishing strokes are drawn through [ink.frag] so the ink color is
  /// modulated with paper-fiber noise on the GPU instead of a flat color.
  final InkShader? inkShader;

  InkPainter({
    this.finished,
    required this.live,
    this.finishing,
    this.opacity = 0.9,
    this.inkShader,
    super.repaint,
  });

  @override
  void paint(ui.Canvas canvas, ui.Size size) {
    // Finished strokes: a single image draw, no per-stroke GPU work. The image
    // was baked at the device pixel ratio, so draw it back down to the logical
    // viewport size.
    if (finished != null) {
      final src = Rect.fromLTWH(
        0,
        0,
        finished!.width.toDouble(),
        finished!.height.toDouble(),
      );
      final dst = Offset.zero & size;
      canvas.drawImageRect(finished!, src, dst, Paint());
    }

    // Live stroke: GPU-powered via drawVertices. When [inkShader] is ready the
    // stroke is drawn per segment through the ink fragment shader so the soft
    // edge, grain and edge darkening match the baked image; otherwise it falls
    // back to a flat vertex-colored draw.
    if (live.pointCount >= 2) {
      final points = live.points;
      final shader = inkShader;
      if (shader != null && shader.isReady) {
        for (var i = 0; i < points.length - 1; i++) {
          drawInkSegment(
            canvas,
            points[i],
            points[i + 1],
            width: AppConstants.defaultInkWidth,
            opacity: opacity,
            viewport: size,
            shader: shader,
          );
        }
      } else {
        for (final vertices in live.build()) {
          canvas.drawVertices(
            vertices,
            BlendMode.srcOver,
            _verticesPaint(opacity),
          );
          vertices.dispose();
        }
      }
    }

    // Finishing stroke: still drawn while its bake is in flight so there is no
    // visible gap when a stroke ends.
    final finishing = this.finishing;
    if (finishing != null && finishing.length >= 2) {
      final shader = inkShader;
      if (shader != null && shader.isReady) {
        for (var i = 0; i < finishing.length - 1; i++) {
          drawInkSegment(
            canvas,
            finishing[i],
            finishing[i + 1],
            width: AppConstants.defaultInkWidth,
            opacity: opacity,
            viewport: size,
            shader: shader,
          );
        }
      } else {
        final vertices = _buildVertices(finishing, opacity);
        for (final v in vertices) {
          canvas.drawVertices(v, BlendMode.srcOver, _verticesPaint(opacity));
          v.dispose();
        }
      }
    }
  }

  Paint _paint(double opacity) => Paint()
    ..color = Colors.white
    ..blendMode = BlendMode.srcOver;

  /// Paint for the flat-color fallback draw call (used when the ink shader is
  /// not ready). Falls back to a flat color so the painter still works without
  /// a shader; the shader path draws per segment via [drawInkSegment] instead.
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
      old.opacity != opacity ||
      old.inkShader != inkShader;
}

/// Draws one segment (p0 -> p1) of an ink stroke through [shader], rebuilding
/// the soft anti-aliased edge in the fragment shader from the segment's
/// centerline (center + dir + halfwidth). Because Flutter's runtime-effect
/// vertex shader does not deliver per-vertex alpha to custom fragment shaders,
/// the edge is reconstructed here so live, finishing and baked ink match.
void drawInkSegment(
  ui.Canvas canvas,
  ui.Offset p0,
  ui.Offset p1, {
  required double width,
  required double opacity,
  required ui.Size viewport,
  required InkShader shader,
}) {
  final d = p1 - p0;
  final dist = d.distance;
  if (dist == 0.0 || !shader.isReady) {
    return;
  }
  final halfwidth = width / 2.0;
  final dir = ui.Offset(d.dx / dist, d.dy / dist);
  final normal = ui.Offset(-dir.dy, dir.dx) * halfwidth;
  final center = (p0 + p1) / 2.0;

  shader.applyUniforms(
    AppConstants.defaultInkColor,
    opacity,
    viewport,
    center: center,
    dir: dir,
    halfwidth: halfwidth,
  );
  final paint = Paint()..shader = shader.shader;

  final l0 = p0 - normal;
  final c0 = p0;
  final r0 = p0 + normal;
  final l1 = p1 - normal;
  final c1 = p1;
  final r1 = p1 + normal;

  // Left half quad: L0, C0, C1, L1.
  _drawInkStrip(canvas, <double>[
    l0.dx,
    l0.dy,
    c0.dx,
    c0.dy,
    c1.dx,
    c1.dy,
    l1.dx,
    l1.dy,
  ], paint);
  // Right half quad: C0, R0, R1, C1.
  _drawInkStrip(canvas, <double>[
    c0.dx,
    c0.dy,
    r0.dx,
    r0.dy,
    r1.dx,
    r1.dy,
    c1.dx,
    c1.dy,
  ], paint);
}

void _drawInkStrip(ui.Canvas canvas, List<double> coords, Paint paint) {
  final vertices = ui.Vertices.raw(
    ui.VertexMode.triangleStrip,
    Float32List.fromList(coords),
  );
  canvas.drawVertices(vertices, BlendMode.srcOver, paint);
  vertices.dispose();
}
