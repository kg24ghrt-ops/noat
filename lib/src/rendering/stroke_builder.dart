import 'dart:typed_data';

import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

/// Builds GPU stroke geometry incrementally.
///
/// Each point is represented by three vertices: left edge, center, right edge.
/// The center vertex carries full alpha while both edges carry alpha zero, so
/// the GPU interpolates a soft anti-aliased edge across every triangle. This
/// replaces [MaskFilter.blur] and removes the per-move CPU re-triangulation.
///
/// Points are appended one at a time with [addPoint]. Only the segment that
/// actually changes (the previous point, now that its successor is known, plus
/// the new tentative end point) is rewritten; earlier points are never touched
/// again. [build] packages the current buffers into a [ui.Vertices] that the
/// caller must dispose after drawing.
class StrokeBuilder {
  StrokeBuilder({
    required double width,
    required Color color,
    double opacity = 1.0,
  }) : _width = width, // ignore: prefer_initializing_formals
       _color = color
           .withValues(alpha: opacity)
           .toARGB32(); // ignore: prefer_initializing_formals

  final double _width;
  final int _color;

  final List<ui.Offset> _points = <ui.Offset>[];
  Float32List _positions = Float32List(0);
  Int32List _colors = Int32List(0);
  int _count = 0;

  /// The number of points appended so far.
  int get pointCount => _points.length;

  /// The points appended so far, in order.
  List<ui.Offset> get points => _points;

  /// The position coordinates (x,y pairs) for the points written so far.
  Float32List get positions => _positions.sublist(0, 6 * _count);

  /// The per-vertex ARGB colors for the vertices written so far.
  Int32List get colors => _colors.sublist(0, 3 * _count);

  /// Appends [point] to the stroke, rewriting only the segment that changed.
  ///
  /// The previous last point is finalized now that its successor is known
  /// (bisector join with width compensation), and the new last point is written
  /// as a tentative end cap.
  void addPoint(ui.Offset point) {
    _points.add(point);
    final n = _points.length;
    if (n < 2) {
      return;
    }
    _ensureCapacity(n);
    _writePoint(n - 2, _normal(n - 2, n));
    _writePoint(n - 1, _normal(n - 1, n));
    _count = n;
  }

  /// Clears all appended points so the builder can be reused for a new stroke.
  void reset() {
    _points.clear();
    _count = 0;
  }

  /// Packages the current buffers into a [ui.Vertices] and returns it.
  ///
  /// The caller must dispose the returned [ui.Vertices] after drawing.
  ui.Vertices build() {
    if (_count < 2) {
      return ui.Vertices.raw(ui.VertexMode.triangleStrip, Float32List(0));
    }
    final positions = _positions.sublist(0, 6 * _count);
    final colors = _colors.sublist(0, 3 * _count);
    return ui.Vertices.raw(
      ui.VertexMode.triangleStrip,
      positions,
      colors: colors,
    );
  }

  void _ensureCapacity(int n) {
    final needPositions = 6 * n;
    final needColors = 3 * n;
    if (_positions.length < needPositions) {
      final cap = (needPositions * 2).clamp(needPositions, 256);
      final copy = Float32List(cap)..setRange(0, _positions.length, _positions);
      _positions = copy;
    }
    if (_colors.length < needColors) {
      final cap = (needColors * 2).clamp(needColors, 128);
      final copy = Int32List(cap)..setRange(0, _colors.length, _colors);
      _colors = copy;
    }
  }

  ui.Offset _normal(int i, int n) {
    final p = _points;
    final half = _width / 2.0;
    if (i == 0) {
      return _unitPerp(p[1] - p[0]) * half;
    }
    if (i == n - 1) {
      return _unitPerp(p[i] - p[i - 1]) * half;
    }
    // Internal point: bisector join with miter width compensation so sharp
    // corners neither thin nor spike.
    final d1 = p[i] - p[i - 1];
    final d2 = p[i + 1] - p[i];
    final n1 = d1.distance;
    final n2 = d2.distance;
    if (n1 == 0 || n2 == 0) {
      final d = n1 > 0 ? d1 : d2;
      return _unitPerp(d) * half;
    }
    final t1 = ui.Offset(d1.dx / n1, d1.dy / n1);
    final t2 = ui.Offset(d2.dx / n2, d2.dy / n2);
    final pi = ui.Offset(-t1.dy, t1.dx);
    final po = ui.Offset(-t2.dy, t2.dx);
    final bisector = ui.Offset(pi.dx + po.dx, pi.dy + po.dy);
    final bd = bisector.distance;
    if (bd < 0.001) {
      return pi * half;
    }
    final dir = ui.Offset(bisector.dx / bd, bisector.dy / bd);
    final cosDev = dir.dx * pi.dx + dir.dy * pi.dy;
    double miter;
    if (cosDev > 0.3) {
      miter = (1.0 / cosDev).clamp(1.0, 3.0);
    } else {
      miter = 1.0;
    }
    return dir * half * miter;
  }

  void _writePoint(int i, ui.Offset normal) {
    final p = _points[i];
    final base = i * 6;
    final c = i * 3;
    _positions[base] = p.dx - normal.dx;
    _positions[base + 1] = p.dy - normal.dy;
    _positions[base + 2] = p.dx;
    _positions[base + 3] = p.dy;
    _positions[base + 4] = p.dx + normal.dx;
    _positions[base + 5] = p.dy + normal.dy;
    // Per-vertex alpha: edges transparent, center opaque. The GPU interpolates
    // this across each triangle for soft anti-aliased edges.
    final center = _color;
    final edge = _color & 0x00FFFFFF;
    _colors[c] = edge;
    _colors[c + 1] = center;
    _colors[c + 2] = edge;
  }

  static ui.Offset _unitPerp(ui.Offset d) {
    final dist = d.distance;
    if (dist == 0) {
      return ui.Offset.zero;
    }
    return ui.Offset(-d.dy / dist, d.dx / dist);
  }
}

/// Draws [points] as a soft ink stroke directly onto [canvas].
///
/// Used for one-off renders (e.g. baking a finished stroke into the cache).
/// The caller need not manage a [StrokeBuilder] or dispose anything.
void drawStroke(
  ui.Canvas canvas,
  List<ui.Offset> points, {
  required double width,
  required Color color,
  double opacity = 1.0,
}) {
  if (points.length < 2) {
    return;
  }
  final builder = StrokeBuilder(width: width, color: color, opacity: opacity);
  for (final point in points) {
    builder.addPoint(point);
  }
  final vertices = builder.build();
  canvas.drawVertices(
    vertices,
    BlendMode.srcOver,
    Paint()..color = Colors.white,
  );
  vertices.dispose();
}
