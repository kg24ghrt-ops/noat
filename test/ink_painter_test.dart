import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/rendering/ink_painter.dart';

void main() {
  group('InkPainter', () {
    test('shouldRepaint is true when the repaint version changes', () {
      final a = InkPainter(
        current: <Offset>[Offset(0, 0), Offset(1, 1)],
        version: 0,
      );
      final b = InkPainter(
        current: <Offset>[Offset(0, 0), Offset(1, 1)],
        version: 1,
      );
      expect(a.shouldRepaint(b), isTrue);
    });

    test('shouldRepaint is false when nothing changed', () {
      final points = <Offset>[Offset(0, 0), Offset(1, 1)];
      final a = InkPainter(current: points, version: 0);
      final b = InkPainter(current: points, version: 0);
      expect(a.shouldRepaint(b), isFalse);
    });
  });
}
