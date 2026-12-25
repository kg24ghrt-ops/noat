import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter_test/flutter_test.dart';

import 'package:noat/src/core/constants.dart';
import 'package:noat/src/features/notebook/document.dart';
import 'package:noat/src/features/notebook/paper_style.dart';

void main() {
  group('Document model', () {
    test('InkStroke round-trips through JSON', () {
      final stroke = InkStroke(
        points: <Offset>[Offset(10, 20), Offset(30, 40)],
        width: 3.5,
        color: Color(0xFF1A2E4A),
      );
      final roundTripped = InkStroke.fromJson(stroke.toJson());
      expect(roundTripped.points, stroke.points);
      expect(roundTripped.width, stroke.width);
      expect(roundTripped.color, stroke.color);
    });

    test('Document round-trips through JSON', () {
      final stroke = InkStroke(points: <Offset>[Offset(1, 2), Offset(3, 4)]);
      final document = Document(
        id: 'doc-1',
        strokes: <InkStroke>[stroke],
        paperStyle: PaperStyles.grid(),
      );
      final roundTripped = Document.fromJson(document.toJson());
      expect(roundTripped.id, document.id);
      expect(roundTripped.strokes.length, 1);
      expect(roundTripped.strokes.first.points, document.strokes.first.points);
      expect(roundTripped.paperStyle.style, PaperStyle.grid);
    });

    test('Document.fromJson falls back to B5 ruled when style missing', () {
      final document = Document.fromJson(<String, dynamic>{'id': 'd'});
      expect(document.paperStyle.style, PaperStyle.ruled);
    });

    test(
      'Document.fromJson throws ArgumentError when style index out of range',
      () {
        expect(
          () => Document.fromJson({
            'id': 'd',
            'paperStyle': {'style': 99},
          }),
          throwsA(isA<ArgumentError>()),
        );
      },
    );

    test(
      'Document.fromJson throws ArgumentError when style index negative',
      () {
        expect(
          () => Document.fromJson({
            'id': 'd',
            'paperStyle': {'style': -1},
          }),
          throwsA(isA<ArgumentError>()),
        );
      },
    );

    test('withStroke and cleared behave correctly', () {
      final document = Document(id: 'd', paperStyle: PaperStyles.blank());
      final stroke = InkStroke(points: <Offset>[Offset(0, 0), Offset(1, 1)]);
      final withStroke = document.withStroke(stroke);
      expect(withStroke.strokes.length, 1);
      expect(document.strokes.isEmpty, isTrue);
      expect(withStroke.cleared().strokes.isEmpty, isTrue);
    });
  });

  group('Paper styles', () {
    test('b5Ruled preset is ruled with B5-appropriate spacing', () {
      final style = PaperStyles.b5Ruled();
      expect(style.style, PaperStyle.ruled);
      expect(style.lineSpacing, 7.0 * AppConstants.mmToLogicalPixels);
      expect(style.marginX, 15.0 * AppConstants.mmToLogicalPixels);
    });

    test('blank and grid presets differ', () {
      expect(PaperStyles.blank().style, PaperStyle.blank);
      expect(PaperStyles.grid().style, PaperStyle.grid);
      expect(PaperStyles.blank(), isNot(equals(PaperStyles.grid())));
    });

    test('copyWith produces a distinct config', () {
      final original = PaperStyles.ruled();
      final copy = original.copyWith(lineSpacing: 40.0);
      expect(copy.lineSpacing, 40.0);
      expect(copy.style, PaperStyle.ruled);
      expect(copy, isNot(equals(original)));
    });

    test('equality reflects all fields', () {
      const a = PaperStyleConfig(style: PaperStyle.ruled, lineSpacing: 28.0);
      const b = PaperStyleConfig(style: PaperStyle.ruled, lineSpacing: 28.0);
      const c = PaperStyleConfig(style: PaperStyle.blank, lineSpacing: 28.0);
      expect(a, b);
      expect(a, isNot(equals(c)));
    });
  });
}
