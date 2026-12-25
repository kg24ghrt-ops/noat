import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

/// Returns the effective device pixel ratio capped so that the rendered image
/// of a [width] x [height] logical viewport never exceeds [maxRenderDimension]
/// physical pixels on its longest side, guarding against OOM on low-memory /
/// high-DPR devices. Used by [InkCache.rebake] and [PaperCache.rebake].
double effectiveRenderDpr(
  double width,
  double height, {
  double maxRenderDimension = 2048,
}) {
  final dpr = ui.PlatformDispatcher.instance.views.first.devicePixelRatio.clamp(
    1.0,
    4.0,
  );
  final longestSide = width > height ? width : height;
  return dpr.clamp(1.0, maxRenderDimension / longestSide);
}

/// Application-wide constants for NOAT.
class AppConstants {
  AppConstants._();

  /// The shader asset loaded by the GPU paper renderer.
  static const String paperShaderAsset = 'shaders/notebook_paper.frag';

  /// Default file name used for document persistence.
  static const String documentFileName = 'noat_document.json';

  /// Default physical paper width in millimetres (B5).
  static const double defaultPaperWidthMm = 176.0;

  /// Default physical paper height in millimetres (B5).
  static const double defaultPaperHeightMm = 250.0;

  /// Conversion factor from millimetres to logical pixels.
  ///
  /// Uses the Flutter baseline of 160 logical pixels per inch:
  ///   logicalPixels = mm * (160 / 25.4)
  static const double mmToLogicalPixels = 160.0 / 25.4;

  /// Default warm off-white B5 notebook paper color.
  static const Color defaultPaperColor = Color(0xFFFCF9F0);

  /// Default ruled-line color (soft blue).
  static const Color defaultRuleColor = Color(0xFF8FA3D8);

  /// Default margin line color (red).
  static const Color defaultMarginColor = Color(0xFFC94545);

  /// Default ink color (dark slate).
  static const Color defaultInkColor = Color(0xFF1A2E4A);

  /// Default ruled line spacing in logical pixels.
  static const double defaultLineSpacing = 28.0;

  /// Default margin line x position in logical pixels.
  static const double defaultMarginX = 56.0;

  /// Default paper grain intensity (0..1).
  static const double defaultGrain = 1.0;

  /// Default crease intensity (0..1).
  static const double defaultCrease = 0.45;

  /// Default edge vignette intensity (0..1).
  static const double defaultEdge = 0.55;

  /// Default stroke width in logical pixels.
  static const double defaultInkWidth = 4.0;

  /// Default ink opacity.
  static const double defaultInkOpacity = 0.9;
}
