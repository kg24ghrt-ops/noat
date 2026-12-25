import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../../core/constants.dart';
import '../notebook/paper_style.dart';

/// A single handwritten stroke: a sequence of sampled pointer points.
class InkStroke {
  final List<Offset> points;
  final double width;
  final Color color;

  InkStroke({
    required this.points,
    this.width = 3.0,
    this.color = const Color(0xFF1A2E4A),
  }) : assert(points.isNotEmpty);

  InkStroke copyWith({List<Offset>? points, double? width, Color? color}) {
    return InkStroke(
      points: points ?? this.points,
      width: width ?? this.width,
      color: color ?? this.color,
    );
  }

  Map<String, dynamic> toJson() => <String, dynamic>{
    'points': points
        .map((p) => <String, double>{'x': p.dx, 'y': p.dy})
        .toList(),
    'width': width,
    'color': color.toARGB32(),
  };

  factory InkStroke.fromJson(Map<String, dynamic> json) {
    final points = (json['points'] as List)
        .cast<Map<String, dynamic>>()
        .map<Offset>((p) => Offset(p['x'] as double, p['y'] as double))
        .toList();
    return InkStroke(
      points: points,
      width: (json['width'] as num).toDouble(),
      color: Color((json['color'] as int).toUnsigned(32)),
    );
  }
}

/// A notebook document: its strokes and paper style.
class Document {
  final String id;
  final List<InkStroke> strokes;
  final PaperStyleConfig paperStyle;

  Document({
    required this.id,
    this.strokes = const <InkStroke>[],
    required this.paperStyle,
  });

  /// Returns a copy with the given fields replaced.
  Document copyWith({
    String? id,
    List<InkStroke>? strokes,
    PaperStyleConfig? paperStyle,
  }) {
    return Document(
      id: id ?? this.id,
      strokes: strokes ?? this.strokes,
      paperStyle: paperStyle ?? this.paperStyle,
    );
  }

  /// Adds [stroke] and returns the updated document.
  Document withStroke(InkStroke stroke) {
    return copyWith(strokes: <InkStroke>[...strokes, stroke]);
  }

  /// Returns a document with all strokes cleared.
  Document cleared() => copyWith(strokes: <InkStroke>[]);

  Map<String, dynamic> toJson() => <String, dynamic>{
    'id': id,
    'paperStyle': <String, dynamic>{
      'style': paperStyle.style.index,
      'lineSpacing': paperStyle.lineSpacing,
      'marginX': paperStyle.marginX,
      'grain': paperStyle.grain,
      'crease': paperStyle.crease,
      'edge': paperStyle.edge,
    },
    'strokes': strokes.map((s) => s.toJson()).toList(),
  };

  factory Document.fromJson(Map<String, dynamic> json) {
    final styleMap = (json['paperStyle'] as Map?)?.cast<String, dynamic>();
    late PaperStyleConfig paperStyle;
    if (styleMap != null) {
      final styleIndex = styleMap['style'] as int?;
      if (styleIndex == null ||
          styleIndex < 0 ||
          styleIndex >= PaperStyle.values.length) {
        throw ArgumentError.value(
          styleIndex,
          'style',
          'PaperStyle index out of range: $styleIndex',
        );
      }
      paperStyle = PaperStyleConfig(
        style: PaperStyle.values[styleIndex],
        lineSpacing:
            (styleMap['lineSpacing'] as num?)?.toDouble() ??
            AppConstants.defaultLineSpacing,
        marginX:
            (styleMap['marginX'] as num?)?.toDouble() ??
            AppConstants.defaultMarginX,
        grain:
            (styleMap['grain'] as num?)?.toDouble() ??
            AppConstants.defaultGrain,
        crease:
            (styleMap['crease'] as num?)?.toDouble() ??
            AppConstants.defaultCrease,
        edge:
            (styleMap['edge'] as num?)?.toDouble() ?? AppConstants.defaultEdge,
      );
    } else {
      paperStyle = PaperStyles.b5Ruled();
    }
    final strokes =
        (json['strokes'] as List?)
            ?.cast<Map<String, dynamic>>()
            .map<InkStroke>((s) => InkStroke.fromJson(s))
            .toList() ??
        <InkStroke>[];
    return Document(
      id: json['id'] as String? ?? 'default',
      strokes: strokes,
      paperStyle: paperStyle,
    );
  }
}
