import 'dart:math';

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/document.dart';

/// Generates deterministic, seeded strokes so every benchmark run replays the
/// exact same input.
///
/// The generator is independent of Flutter rendering: it produces
/// [Offset] points only. The benchmark runner feeds them through the real
/// input path (the same [GestureDetector] handlers a finger uses).
class SeededStrokes {
  late Random _random;

  SeededStrokes(int seed) {
    _random = Random(seed);
  }

  /// Reset the generator with a new seed (replayable sequence).
  void reseed(int seed) {
    _random = Random(seed);
  }

  /// A jittery stroke of [pointCount] points starting at [origin], advancing
  /// [stepX] per point with vertical jitter up to [jitterY].
  List<Offset> stroke({
    required int pointCount,
    required Offset origin,
    required double stepX,
    required double jitterY,
  }) {
    final points = <Offset>[];
    for (var i = 0; i < pointCount; i++) {
      points.add(Offset(
        origin.dx + i * stepX,
        origin.dy + (_random.nextDouble() - 0.5) * jitterY,
      ));
    }
    return points;
  }

  /// A long, mostly straight stroke of [pointCount] points.
  List<Offset> longStroke({
    required int pointCount,
    required Offset origin,
    required double stepX,
  }) {
    final points = <Offset>[];
    for (var i = 0; i < pointCount; i++) {
      points.add(Offset(origin.dx + i * stepX, origin.dy + i * 0.1));
    }
    return points;
  }

  /// [count] strokes of roughly [pointsPerStroke] points each, fanned across
  /// the page starting at [origin].
  List<InkStroke> manyStrokes({
    required int count,
    required int pointsPerStroke,
    required Offset origin,
    double width = 4.0,
  }) {
    final strokes = <InkStroke>[];
    for (var i = 0; i < count; i++) {
      final points = stroke(
        pointCount: pointsPerStroke,
        origin: Offset(origin.dx + i * 2.0, origin.dy + i * 1.0),
        stepX: 1.0,
        jitterY: 3.0,
      );
      strokes.add(InkStroke(
        points: points,
        width: width,
      ));
    }
    return strokes;
  }
}
