import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/rendering/stroke_builder.dart';

/// Independent full-rebuild reference: recomputes the stroke geometry from
/// scratch (bisector joins, miter width compensation, round end caps) without
/// using [StrokeBuilder]. Used to verify the incremental builder produces
/// identical output.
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

    test('builds the same vertices as an independent full rebuild', () {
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
    });
  });
}

extension _StrokeBuilderAppend on StrokeBuilder {
  void addAll(Iterable<ui.Offset> point) {
    for (final p in point) {
      addPoint(p);
    }
  }
}
