import 'dart:ui';

import 'package:flutter_test/flutter_test.dart';
import 'package:noat/src/features/notebook/document.dart';
import 'package:noat/src/rendering/ink_cache.dart';

void main() {
  group('InkCache', () {
    InkStroke stroke() =>
        InkStroke(points: <Offset>[Offset(0, 0), Offset(50, 50)], width: 3.0);

    test('rebake produces a non-null cached image', () async {
      final cache = InkCache();
      await cache.rebake(<InkStroke>[stroke()], size: const Size(100, 100));
      expect(cache.image, isNotNull);
      cache.dispose();
    });

    test('rebake with the same style/viewport keeps an image', () async {
      final cache = InkCache();
      await cache.rebake(<InkStroke>[stroke()], size: const Size(100, 100));
      await cache.rebake(<InkStroke>[stroke()], size: const Size(100, 100));
      expect(cache.image, isNotNull);
      cache.dispose();
    });

    test('clear drops the cached image', () async {
      final cache = InkCache();
      await cache.rebake(<InkStroke>[stroke()], size: const Size(100, 100));
      expect(cache.image, isNotNull);
      cache.clear();
      expect(cache.image, isNull);
      cache.dispose();
    });

    test('dispose releases the image without throwing', () async {
      final cache = InkCache();
      await cache.rebake(<InkStroke>[stroke()], size: const Size(100, 100));
      cache.dispose();
      expect(cache.image, isNull);
    });

    test('rebake with no strokes leaves image null', () async {
      final cache = InkCache();
      await cache.rebake(<InkStroke>[], size: const Size(100, 100));
      expect(cache.image, isNull);
      cache.dispose();
    });
  });
}
