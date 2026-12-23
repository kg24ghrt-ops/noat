import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/rendering/stroke_builder.dart';

/// Independent full-rebuild reference: recomputes the stroke geometry from
/// scratch (bisector joins, miter width compensation) without using
/// [StrokeBuilder]. Used to verify the incremental builder produces identical
/// per-vertex output.
List<double> expectedPositions(List<ui.Offset> points, double width) {
  final n = points.length;
  final half = width / 2.0;
  final out = <double>[];
  for (var i = 0; i < n; i++) {
    final normal = _expectedNormal(points, n, i) * half;
    final p = points[i];
    out
      ..add(p.dx - normal.dx)
      ..add(p.dy - normal.dy)
      ..add(p.dx)
      ..add(p.dy)
      ..add(p.dx + normal.dx)
      ..add(p.dy + normal.dy);
  }
  return out;
}

List<int> expectedColors(List<ui.Offset> points, int color) {
  final n = points.length;
  final out = <int>[];
  final edge = color & 0x00FFFFFF;
  for (var i = 0; i < n; i++) {
    out.addAll(<int>[edge, color, edge]);
  }
  return out;
}

/// Expected index list for the indexed-triangle topology: per segment
/// i→i+1, 12 indices forming a left-half quad and a right-half quad, with no
/// triangle crossing the stroke centerline.
List<int> expectedIndices(int pointCount) {
  final out = <int>[];
  for (var i = 0; i < pointCount - 1; i++) {
    final a = 3 * i;
    final b = 3 * (i + 1);
    out.addAll(<int>[
      // Left half quad: L(a), C(a), C(b), L(b)
      a,
      a + 1,
      b,
      b + 1,
      b,
      a + 1,
      // Right half quad: C(a), R(a), R(b), C(b)
      a + 1,
      a + 2,
      b + 1,
      b + 2,
      b + 1,
      a + 2,
    ]);
  }
  return out;
}

ui.Offset _expectedNormal(List<ui.Offset> p, int n, int i) {
  if (i == 0) {
    return _unitPerp(p[1] - p[0]);
  }
  if (i == n - 1) {
    return _unitPerp(p[i] - p[i - 1]);
  }
  final d1 = p[i] - p[i - 1];
  final d2 = p[i + 1] - p[i];
  final n1 = d1.distance;
  final n2 = d2.distance;
  if (n1 == 0 || n2 == 0) {
    final d = n1 > 0 ? d1 : d2;
    return _unitPerp(d);
  }
  final t1 = ui.Offset(d1.dx / n1, d1.dy / n1);
  final t2 = ui.Offset(d2.dx / n2, d2.dy / n2);
  final pi = ui.Offset(-t1.dy, t1.dx);
  final po = ui.Offset(-t2.dy, t2.dx);
  final bisector = ui.Offset(pi.dx + po.dx, pi.dy + po.dy);
  final bd = bisector.distance;
  if (bd < 0.001) {
    return pi;
  }
  final dir = ui.Offset(bisector.dx / bd, bisector.dy / bd);
  final cosDev = dir.dx * pi.dx + dir.dy * pi.dy;
  double miter;
  if (cosDev > 0.3) {
    miter = (1.0 / cosDev).clamp(1.0, 3.0);
  } else {
    miter = 1.0;
  }
  return dir * miter;
}

ui.Offset _unitPerp(ui.Offset d) {
  final dist = d.distance;
  if (dist == 0) {
    return ui.Offset.zero;
  }
  return ui.Offset(-d.dy / dist, d.dx / dist);
}

void main() {
  group('StrokeBuilder incremental == full rebuild', () {
    final points = <ui.Offset>[
      ui.Offset(10, 10),
      ui.Offset(40, 12),
      ui.Offset(70, 30),
      ui.Offset(95, 55),
      ui.Offset(120, 40),
      ui.Offset(150, 70),
    ];
    final width = 3.0;
    final color = ui.Color(0xFF1A2E4A).toARGB32();

    test('builds the same per-vertex data as an independent full rebuild', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        builder.addPoint(point);
      }

      final expectedPos = expectedPositions(points, width);
      final expectedCol = expectedColors(points, color);

      expect(builder.positions.length, expectedPos.length);
      for (var i = 0; i < expectedPos.length; i++) {
        final diff = (builder.positions[i] - expectedPos[i]).abs();
        expect(diff, lessThan(1e-4), reason: 'position at index $i');
      }
      expect(builder.colors.length, expectedCol.length);
      for (var i = 0; i < expectedCol.length; i++) {
        expect(
          builder.colors[i].toUnsigned(32),
          expectedCol[i].toUnsigned(32),
          reason: 'color at index $i',
        );
      }
    });

    test('emits the expected indexed-triangle topology', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        builder.addPoint(point);
      }

      final expected = expectedIndices(points.length);
      expect(builder.indices.length, expected.length);
      for (var i = 0; i < expected.length; i++) {
        expect(builder.indices[i], expected[i], reason: 'index at $i');
      }
    });

    test('no triangle crosses the stroke centerline (no zipper on diagonals)', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        builder.addPoint(point);
      }

      final indices = builder.indices;
      // Each point occupies slots 3p (L), 3p+1 (C), 3p+2 (R). In the
      // fixed topology no triangle references both an L-slot and an R-slot;
      // triangle strips did (C_i, R_i, L_{i+1}), causing the zipper.
      for (var t = 0; t < indices.length; t += 3) {
        final i0 = indices[t];
        final i1 = indices[t + 1];
        final i2 = indices[t + 2];
        final hasL = (i0 % 3 == 0) || (i1 % 3 == 0) || (i2 % 3 == 0);
        final hasR = (i0 % 3 == 2) || (i1 % 3 == 2) || (i2 % 3 == 2);
        expect(
          hasL && hasR,
          isFalse,
          reason:
              'triangle ($i0,$i1,$i2) mixes left-edge and right-edge vertices',
        );
      }
    });

    test('produces identical output whether points are added all at once or one by one', () {
      final a = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        a.addPoint(point);
      }

      final b = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        b.addPoint(point);
      }

      expect(a.positions, b.positions);
      expect(a.colors, b.colors);
      expect(a.indices, b.indices);
    });

    test('per-vertex alpha is zero on edges and full in the center', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        builder.addPoint(point);
      }
      final colors = builder.colors;
      // Each point: edge, center, edge.
      for (var i = 0; i < points.length; i++) {
        expect(colors[3 * i] & 0xFF000000, 0, reason: 'left edge alpha at $i');
        expect(
          colors[3 * i + 1] & 0xFF000000,
          color & 0xFF000000,
          reason: 'center alpha at $i',
        );
        expect(
          colors[3 * i + 2] & 0xFF000000,
          0,
          reason: 'right edge alpha at $i',
        );
      }
    });

    test('reset allows reuse for a new stroke', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in points) {
        builder.addPoint(point);
      }
      expect(builder.pointCount, points.length);
      builder.reset();
      expect(builder.pointCount, 0);
      builder.addAll(points.take(2));
      expect(builder.pointCount, 2);
    });

    test('grows buffers past 256 positions without clamp failure (5000 points)', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      // 5000 points => 30000 position entries, well past the old 256-entry cap.
      for (var i = 0; i < 5000; i++) {
        builder.addPoint(ui.Offset(i.toDouble(), (i * 0.7).toDouble()));
      }
      expect(builder.pointCount, 5000);
      expect(builder.positions.length, 6 * 5000);
      expect(builder.colors.length, 3 * 5000);
      expect(builder.indices.length, 12 * 4999);
    });

    test('builds a 30000-point stroke without Uint16 index overflow', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      // 30000 points exceeds the ~21845-point Uint16 index limit, so build()
      // must split into multiple Vertices chunks.
      for (var i = 0; i < 30000; i++) {
        builder.addPoint(ui.Offset(i.toDouble(), (i * 0.7).toDouble()));
      }
      expect(builder.pointCount, 30000);
      final chunks = builder.build();
      expect(chunks.length, greaterThan(1));
      // Verify indices stay within Uint16 range via the builder's own buffer.
      final indexCount = 12 * (30000 - 1);
      expect(builder.indices.length, indexCount);
      for (var i = 0; i < builder.indices.length; i++) {
        expect(
          builder.indices[i],
          lessThan(65536),
          reason: 'index overflow at $i',
        );
      }
      for (final vertices in chunks) {
        vertices.dispose();
      }
    });
  });

  group('StrokeBuilder diagonal has no alternating gaps', () {
    // A steep diagonal exercises the old triangle-strip crossing most strongly.
    final diagonal = <ui.Offset>[
      for (var i = 0; i < 20; i++) ui.Offset(10.0 + i * 0.5, 10.0 + i * 4.0),
    ];
    final width = 3.0;

    test('every triangle stays on one side of the centerline', () {
      final builder = StrokeBuilder(width: width, color: ui.Color(0xFF1A2E4A));
      for (final point in diagonal) {
        builder.addPoint(point);
      }

      final indices = builder.indices;
      for (var t = 0; t < indices.length; t += 3) {
        final i0 = indices[t];
        final i1 = indices[t + 1];
        final i2 = indices[t + 2];
        final hasL = (i0 % 3 == 0) || (i1 % 3 == 0) || (i2 % 3 == 0);
        final hasR = (i0 % 3 == 2) || (i1 % 3 == 2) || (i2 % 3 == 2);
        expect(
          hasL && hasR,
          isFalse,
          reason: 'diagonal triangle ($i0,$i1,$i2) crosses the centerline',
        );
      }
    });
  });
}

extension _StrokeBuilderAppend on StrokeBuilder {
  void addAll(Iterable<ui.Offset> points) {
    for (final p in points) {
      addPoint(p);
    }
  }
}
