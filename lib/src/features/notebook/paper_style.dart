import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../../core/constants.dart';

/// The kind of ruling printed on the notebook paper.
enum PaperStyle { blank, ruled, grid }

/// Immutable configuration describing how a notebook page should look.
///
/// All measurements are in logical pixels unless noted.
class PaperStyleConfig {
  /// The ruling style.
  final PaperStyle style;

  /// Distance between ruled/grid lines in logical pixels.
  final double lineSpacing;

  /// X position of the red margin line in logical pixels.
  final double marginX;

  /// Base paper color.
  final Color paperColor;

  /// Ruled / grid line color.
  final Color ruleColor;

  /// Margin line color.
  final Color marginColor;

  /// Paper fiber/grain intensity (0..1).
  final double grain;

  /// Center crease intensity (0..1).
  final double crease;

  /// Edge vignette intensity (0..1).
  final double edge;

  /// Physical paper width in millimetres.
  final double widthMm;

  /// Physical paper height in millimetres.
  final double heightMm;

  const PaperStyleConfig({
    required this.style,
    this.lineSpacing = AppConstants.defaultLineSpacing,
    this.marginX = AppConstants.defaultMarginX,
    this.paperColor = AppConstants.defaultPaperColor,
    this.ruleColor = AppConstants.defaultRuleColor,
    this.marginColor = AppConstants.defaultMarginColor,
    this.grain = AppConstants.defaultGrain,
    this.crease = AppConstants.defaultCrease,
    this.edge = AppConstants.defaultEdge,
    this.widthMm = AppConstants.defaultPaperWidthMm,
    this.heightMm = AppConstants.defaultPaperHeightMm,
  });

  /// Returns the page size in logical pixels for the given [devicePixelRatio].
  ///
  /// Converts the physical millimetre dimensions to logical pixels using the
  /// Flutter baseline of 160 logical pixels per inch.
  Size pageSize(double devicePixelRatio) {
    final logicalPixelsPerMm = 160.0 / 25.4;
    return Size(widthMm * logicalPixelsPerMm, heightMm * logicalPixelsPerMm);
  }

  PaperStyleConfig copyWith({
    PaperStyle? style,
    double? lineSpacing,
    double? marginX,
    Color? paperColor,
    Color? ruleColor,
    Color? marginColor,
    double? grain,
    double? crease,
    double? edge,
    double? widthMm,
    double? heightMm,
  }) {
    return PaperStyleConfig(
      style: style ?? this.style,
      lineSpacing: lineSpacing ?? this.lineSpacing,
      marginX: marginX ?? this.marginX,
      paperColor: paperColor ?? this.paperColor,
      ruleColor: ruleColor ?? this.ruleColor,
      marginColor: marginColor ?? this.marginColor,
      grain: grain ?? this.grain,
      crease: crease ?? this.crease,
      edge: edge ?? this.edge,
      widthMm: widthMm ?? this.widthMm,
      heightMm: heightMm ?? this.heightMm,
    );
  }

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is PaperStyleConfig &&
          runtimeType == other.runtimeType &&
          style == other.style &&
          lineSpacing == other.lineSpacing &&
          marginX == other.marginX &&
          paperColor == other.paperColor &&
          ruleColor == other.ruleColor &&
          marginColor == other.marginColor &&
          grain == other.grain &&
          crease == other.crease &&
          edge == other.edge &&
          widthMm == other.widthMm &&
          heightMm == other.heightMm;

  @override
  int get hashCode => Object.hash(
    style,
    lineSpacing,
    marginX,
    paperColor.toARGB32(),
    ruleColor.toARGB32(),
    marginColor.toARGB32(),
    grain,
    crease,
    edge,
    widthMm,
    heightMm,
  );
}

/// Preset paper styles.
class PaperStyles {
  PaperStyles._();

  /// Default B5 Asian notebook paper: ruled, warm off-white, soft blue rules,
  /// red margin line, subtle grain and crease. B5 = 176 × 250 mm.
  static PaperStyleConfig b5Ruled() => const PaperStyleConfig(
    style: PaperStyle.ruled,
    lineSpacing: 7.0 * AppConstants.mmToLogicalPixels,
    marginX: 15.0 * AppConstants.mmToLogicalPixels,
    paperColor: Color(0xFFFCF9F0),
    ruleColor: Color(0xFF8FA3D8),
    marginColor: Color(0xFFC94545),
    grain: 1.0,
    crease: 0.45,
    edge: 0.55,
    widthMm: 176.0,
    heightMm: 250.0,
  );

  /// Generic ruled paper (A4): 210 × 297 mm with 8 mm ruled spacing.
  static PaperStyleConfig ruled() => const PaperStyleConfig(
    style: PaperStyle.ruled,
    lineSpacing: 8.0 * AppConstants.mmToLogicalPixels,
    marginX: 20.0 * AppConstants.mmToLogicalPixels,
    paperColor: Color(0xFFFCF9F0),
    ruleColor: Color(0xFF8FA3D8),
    marginColor: Color(0xFFC94545),
    grain: 1.0,
    crease: 0.4,
    edge: 0.5,
    widthMm: 210.0,
    heightMm: 297.0,
  );

  /// Blank paper (B5): 176 × 250 mm with no ruling.
  static PaperStyleConfig blank() => const PaperStyleConfig(
    style: PaperStyle.blank,
    lineSpacing: 7.0 * AppConstants.mmToLogicalPixels,
    marginX: 15.0 * AppConstants.mmToLogicalPixels,
    paperColor: Color(0xFFFCF9F0),
    ruleColor: Color(0xFF8FA3D8),
    marginColor: Color(0xFFC94545),
    grain: 1.0,
    crease: 0.45,
    edge: 0.55,
    widthMm: 176.0,
    heightMm: 250.0,
  );

  /// Graph/grid paper (A5): 148 × 210 mm with 5 mm grid spacing.
  static PaperStyleConfig grid() => const PaperStyleConfig(
    style: PaperStyle.grid,
    lineSpacing: 5.0 * AppConstants.mmToLogicalPixels,
    marginX: 12.0 * AppConstants.mmToLogicalPixels,
    paperColor: Color(0xFFFCF9F0),
    ruleColor: Color(0xFF8FA3D8),
    marginColor: Color(0xFFC94545),
    grain: 0.8,
    crease: 0.35,
    edge: 0.5,
    widthMm: 148.0,
    heightMm: 210.0,
  );
}
