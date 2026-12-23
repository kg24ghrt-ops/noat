import 'dart:typed_data';

import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

/// Builds GPU stroke geometry incrementally.
///
/// Each point is represented by three vertices: left edge, center, right edge.
/// The center vertex carries full alpha while both edges carry alpha zero, so
/// the GPU interpolates a soft anti-aliased edge across every triangle.
///
/// Geometry is emitted with [VertexMode.triangles] and an index list rather
/// than a triangle strip. A triangle strip emits triangles such as
/// (C_i, R_i, L_{i+1}) that cross the stroke centerline; on steep diagonals
/// the per-vertex alpha interpolates 1→0→0 then 0→0→1 across those crossing
/// triangles, producing alternating transparent bands (a sawtooth / zipper
/// pattern). With indexed triangles each segment i→i+1 is split into a left
/// half quad (edge→center→center→edge) and a right half quad
/// (center→edge→edge→center), so no triangle crosses the centerline and the
/// soft edge is continuous.
///
/// Points are appended one at a time with [addPoint]. Only the segment that
/// actually changes (the previous point, now that its successor is known,
/// plus the new tentative end point) is rewritten; earlier points are never
/// touched again. Only the indices for the new segment are appended. [build]
/// packages the current buffers into a [ui.Vertices] that the caller must
/// dispose after drawing.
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
  Uint16List _indices = Uint16List(0);
  int _count = 0;
  int _indexCount = 0;

  /// The number of points appended so far.
  int get pointCount => _points.length;

  /// The points appended so far, in order.
  List<ui.Offset> get points => _points;

  /// The position coordinates (x,y pairs) for the vertices written so far.
  ///
  /// Returned as a view of the backing buffer (no copy) so [build] can package
  /// them without allocating.
  Float32List get positions => _positions.buffer.asFloat32List(0, 6 * _count);

  /// The per-vertex ARGB colors for the vertices written so far.
  ///
  /// Returned as a view of the backing buffer (no copy).
  Int32List get colors => _colors.buffer.asInt32List(0, 3 * _count);

  /// The index list for the triangles written so far.
  ///
  /// Returned as a view of the backing buffer (no copy). Values are absolute
  /// vertex indices; [build] rebases them per chunk.
  Uint16List get indices => _indices.buffer.asUint16List(0, _indexCount);

  /// Appends [point] to the stroke, rewriting only the segment that changed.
  ///
  /// The previous last point is finalized now that its successor is known
  /// (bisector join with width compensation), and the new last point is written
  /// as a tentative end cap. Indices are appended only for the new segment.
  void addPoint(ui.Offset point) {
    _points.add(point);
    final n = _points.length;
    if (n < 2) {
      return;
    }
    _ensureCapacity(n);
    _writePoint(n - 2, _normal(n - 2, n));
    _writePoint(n - 1, _normal(n - 1, n));
    _emitSegmentIndices(n - 2);
    _count = n;
  }

  /// Clears all appended points so the builder can be reused for a new stroke.
  void reset() {
    _points.clear();
    _count = 0;
    _indexCount = 0;
  }

  /// Maximum points per [ui.Vertices] chunk to stay within the Uint16 index
  /// range. Each point emits 3 vertices (L, C, R), so the max vertex index is
  /// 3*n-1. Uint16 max is 65535, giving n <= 21845. 20,000 leaves a safety
  /// margin. Strokes larger than this are split into multiple chunks.
  static const int _maxPointsPerChunk = 20000;

  /// Packages the current buffers into one or more [ui.Vertices] and returns
  /// them as a list.
  ///
  /// Strokes with more than [_maxPointsPerChunk] points are split into multiple
  /// chunks, each with its own index buffer rebased to chunk-relative vertex
  /// indices, because [ui.Vertices.raw] only accepts [Uint16List] indices.
  ///
  /// The caller must dispose every returned [ui.Vertices] after drawing.
  List<ui.Vertices> build() {
    if (_count < 2) {
      return <ui.Vertices>[
        ui.Vertices.raw(
          ui.VertexMode.triangles,
          Float32List(0),
          colors: Int32List(0),
          indices: Uint16List(0),
        ),
      ];
    }
    final chunks = <ui.Vertices>[];
    var start = 0;
    while (start < _count) {
      final end = (start + _maxPointsPerChunk).clamp(0, _count);
      final pointCount = end - start;
      // Position and color views are zero-copy slices of the backing buffer.
      final posView = _positions.buffer.asFloat32List(
        6 * start,
        6 * pointCount,
      );
      final colView = _colors.buffer.asInt32List(3 * start, 3 * pointCount);
      // Indices must be rebased from absolute to chunk-relative vertex indices.
      final idxView = _rebasedIndices(start, end);
      chunks.add(
        ui.Vertices.raw(
          ui.VertexMode.triangles,
          posView,
          colors: colView,
          indices: idxView,
        ),
      );
      start = end;
    }
    return chunks;
  }

  /// Returns the index buffer for segments [start, end) with each index value
  /// rebased from absolute to chunk-relative (subtracts 3*start).
  ///
  /// Indices are copied (not viewed) because values must change; positions and
  /// colors use zero-copy views instead.
  Uint16List _rebasedIndices(int start, int end) {
    final segmentCount = end - start - 1;
    if (segmentCount <= 0) {
      return Uint16List(0);
    }
    final indexCount = 12 * segmentCount;
    final result = Uint16List(indexCount);
    final vertexOffset = 3 * start;
    var dst = 0;
    for (var seg = start; seg < end - 1; seg++) {
      final srcBase = 12 * seg;
      for (var k = 0; k < 12; k++) {
        result[dst] = _indices[srcBase + k] - vertexOffset;
        dst++;
      }
    }
    return result;
  }

  void _ensureCapacity(int n) {
    final needPositions = 6 * n;
    final needColors = 3 * n;
    final needIndices = 12 * (n - 1);
    if (_positions.length < needPositions) {
      final cap = needPositions * 2;
      final copy = Float32List(cap)..setRange(0, _positions.length, _positions);
      _positions = copy;
    }
    if (_colors.length < needColors) {
      final cap = needColors * 2;
      final copy = Int32List(cap)..setRange(0, _colors.length, _colors);
      _colors = copy;
    }
    if (_indices.length < needIndices) {
      final cap = needIndices * 2;
      final copy = Uint16List(cap)..setRange(0, _indices.length, _indices);
      _indices = copy;
    }
  }

  /// Appends the 12 indices (4 triangles) for segment (n-2) → (n-1).
  void _emitSegmentIndices(int first) {
    // Vertex slots: point p occupies 3p, 3p+1, 3p+2 = L, C, R.
    final a = 3 * first; // L(first), C(first), R(first)
    final b = 3 * (first + 1); // L(first+1), C(first+1), R(first+1)
    final base = _indexCount;
    // Left half quad: L(a), C(a), C(b), L(b)
    _indices[base] = a;
    _indices[base + 1] = a + 1;
    _indices[base + 2] = b;
    _indices[base + 3] = b + 1;
    _indices[base + 4] = b;
    _indices[base + 5] = a + 1;
    // Right half quad: C(a), R(a), R(b), C(b)
    _indices[base + 6] = a + 1;
    _indices[base + 7] = a + 2;
    _indices[base + 8] = b + 1;
    _indices[base + 9] = b + 2;
    _indices[base + 10] = b + 1;
    _indices[base + 11] = a + 2;
    _indexCount += 12;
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
  for (final vertices in builder.build()) {
    canvas.drawVertices(
      vertices,
      BlendMode.srcOver,
      Paint()..color = Colors.white,
    );
    vertices.dispose();
  }
}
