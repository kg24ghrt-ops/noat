
import 'package:flutter/material.dart';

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
  });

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
          edge == other.edge;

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
      );
}

/// Preset paper styles.
class PaperStyles {
  PaperStyles._();

  /// Default B5 Asian notebook paper: ruled, warm off-white, soft blue rules,
  /// red margin line, subtle grain and crease.
  static PaperStyleConfig b5Ruled() => const PaperStyleConfig(
        style: PaperStyle.ruled,
        lineSpacing: 28.0,
        marginX: 56.0,
        paperColor: Color(0xFFFCF9F0),
        ruleColor: Color(0xFF8FA3D8),
        marginColor: Color(0xFFC94545),
        grain: 1.0,
        crease: 0.45,
        edge: 0.55,
      );

  /// Generic ruled paper with wider spacing.
  static PaperStyleConfig ruled() => const PaperStyleConfig(
        style: PaperStyle.ruled,
        lineSpacing: 34.0,
        marginX: 64.0,
        paperColor: Color(0xFFFCF9F0),
        ruleColor: Color(0xFF8FA3D8),
        marginColor: Color(0xFFC94545),
        grain: 1.0,
        crease: 0.4,
        edge: 0.5,
      );

  /// Blank paper (no ruling).
  static PaperStyleConfig blank() => const PaperStyleConfig(
        style: PaperStyle.blank,
        lineSpacing: 28.0,
        marginX: 56.0,
        paperColor: Color(0xFFFCF9F0),
        ruleColor: Color(0xFF8FA3D8),
        marginColor: Color(0xFFC94545),
        grain: 1.0,
        crease: 0.45,
        edge: 0.55,
      );

  /// Graph/grid paper.
  static PaperStyleConfig grid() => const PaperStyleConfig(
        style: PaperStyle.grid,
        lineSpacing: 24.0,
        marginX: 56.0,
        paperColor: Color(0xFFFCF9F0),
        ruleColor: Color(0xFF8FA3D8),
        marginColor: Color(0xFFC94545),
        grain: 0.8,
        crease: 0.35,
        edge: 0.5,
      );
}
