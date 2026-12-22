import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/rendering/ink_painter.dart';
import 'package:noat/src/rendering/stroke_builder.dart';

void main() {
  group('InkPainter', () {
    test('shouldRepaint is true when the repaint version changes', () {
      final a = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        version: 0,
      );
      final b = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        version: 1,
      );
      expect(a.shouldRepaint(b), isTrue);
    });

    test('shouldRepaint is false when nothing changed', () {
      final builder = StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A));
      builder.addPoint(const Offset(0, 0));
      builder.addPoint(const Offset(1, 1));
      final a = InkPainter(live: builder, version: 0);
      final b = InkPainter(live: builder, version: 0);
      expect(a.shouldRepaint(b), isFalse);
    });
  });
}
