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

    test('stale bake is discarded when a clear happens meanwhile', () async {
      final cache = InkCache();
      final s1 = stroke();
      final s2 = InkStroke(
        points: <Offset>[Offset(0, 0), Offset(60, 60)],
        width: 3.0,
      );

      await cache.rebake(<InkStroke>[s1], size: const Size(100, 100));
      expect(cache.image, isNotNull);

      final later = cache.rebake(<InkStroke>[
        s1,
        s2,
      ], size: const Size(100, 100));
      cache.clear(); // invalidates the in-flight bake
      expect(cache.image, isNull);

      await later; // stale: disposed and discarded
      expect(cache.image, isNull);
      cache.dispose();
    });

    test(
      'incremental bake composites new strokes on top of the existing image',
      () async {
        final cache = InkCache();
        final s1 = stroke();
        final s2 = InkStroke(
          points: <Offset>[Offset(0, 0), Offset(60, 60)],
          width: 3.0,
        );

        await cache.rebake(<InkStroke>[s1], size: const Size(100, 100));
        expect(cache.image, isNotNull);

        // Only s2 is composited on top of the existing image.
        await cache.rebake(<InkStroke>[s1, s2], size: const Size(100, 100));
        expect(cache.image, isNotNull);
        cache.dispose();
      },
    );

    test('two quick strokes in a row both end up in the cache', () async {
      final cache = InkCache();
      final s1 = stroke();
      final s2 = InkStroke(
        points: <Offset>[Offset(0, 0), Offset(60, 60)],
        width: 3.0,
      );

      final first = cache.rebake(<InkStroke>[s1], size: const Size(100, 100));
      final second = cache.rebake(<InkStroke>[
        s1,
        s2,
      ], size: const Size(100, 100));
      await second;
      await first; // stale: disposed and discarded
      expect(cache.image, isNotNull);
      cache.dispose();
    });

    test(
      'rebake of a 5000-point stroke completes without buffer overflow',
      () async {
        final cache = InkCache();
        final points = <Offset>[];
        for (var i = 0; i < 5000; i++) {
          points.add(Offset(i * 0.02, (i * 0.015).toDouble()));
        }
        final longStroke = InkStroke(points: points, width: 3.0);

        await cache.rebake(<InkStroke>[longStroke], size: const Size(100, 100));
        expect(cache.image, isNotNull);
        cache.dispose();
      },
    );

    test('rebake after viewport resize rebakes instead of stretching', () async {
      final cache = InkCache();
      final s1 = stroke();

      await cache.rebake(<InkStroke>[s1], size: const Size(100, 100));
      final firstImage = cache.image;
      expect(firstImage, isNotNull);

      // Same strokes at a larger viewport must produce a larger image (rebake,
      // not stretch).
      await cache.rebake(<InkStroke>[s1], size: const Size(200, 200));
      final secondImage = cache.image;
      expect(secondImage, isNotNull);
      expect(secondImage!.width, greaterThan(firstImage!.width));
      cache.dispose();
    });
  });
}
