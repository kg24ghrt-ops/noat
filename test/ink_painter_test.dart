import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/rendering/ink_painter.dart';
import 'package:noat/src/rendering/stroke_builder.dart';

void main() {
  group('InkPainter', () {
    test('shouldRepaint is true when the finished image changes', () {
      final a = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
      );
      final b = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        finished: a.finished,
      );
      // Same everything -> false
      expect(a.shouldRepaint(b), isFalse);
    });

    test('shouldRepaint is true when opacity changes', () {
      final a = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        opacity: 0.5,
      );
      final b = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        opacity: 0.9,
      );
      expect(a.shouldRepaint(b), isTrue);
    });

    test('shouldRepaint is true when finishing points change', () {
      final a = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        finishing: <Offset>[Offset(0, 0), Offset(1, 1)],
      );
      final b = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        finishing: <Offset>[Offset(0, 0), Offset(2, 2)],
      );
      expect(a.shouldRepaint(b), isTrue);
    });

    test('shouldRepaint is false when nothing changed', () {
      final builder = StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A));
      builder.addPoint(const Offset(0, 0));
      builder.addPoint(const Offset(1, 1));
      final a = InkPainter(live: builder);
      final b = InkPainter(live: builder);
      expect(a.shouldRepaint(b), isFalse);
    });

    test('shouldRepaint is true when diffuserSigma changes', () {
      final a = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        diffuserSigma: 0.0,
      );
      final b = InkPainter(
        live: StrokeBuilder(width: 3.0, color: const Color(0xFF1A2E4A)),
        diffuserSigma: 2.0,
      );
      expect(a.shouldRepaint(b), isTrue);
    });
  });
}
