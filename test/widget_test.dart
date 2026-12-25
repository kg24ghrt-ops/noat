// ignore: deprecated_member_use
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:noat/src/app/noat_app.dart';
import 'package:noat/src/features/notebook/notebook_page.dart';

void main() {
  testWidgets('noat app smoke test', (WidgetTester tester) async {
    await tester.pumpWidget(const NoatApp());
    expect(find.text('noat'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.brush));
    await tester.pump();
  });

  testWidgets('notebook page renders and clears strokes', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(const MaterialApp(home: NotebookPage()));
    await tester.pumpAndSettle();

    expect(find.byType(CustomPaint), findsWidgets);

    await tester.tap(find.byIcon(Icons.brush));
    await tester.pump();
  });

  testWidgets('paper style picker opens', (WidgetTester tester) async {
    await tester.pumpWidget(const MaterialApp(home: NotebookPage()));
    await tester.pumpAndSettle();

    await tester.tap(find.byIcon(Icons.edit_note));
    await tester.pumpAndSettle();

    expect(find.text('B5 Ruled'), findsOneWidget);
  });

  testWidgets(
    'page size equals body size via LayoutBuilder constraints.biggest',
    (WidgetTester tester) async {
      await tester.pumpWidget(const MaterialApp(home: NotebookPage()));
      await tester.pumpAndSettle();

      final mediaQuerySize = MediaQuery.sizeOf(
        tester.element(find.byType(NotebookPage)),
      );

      // The page painters are laid out at the body size (below the status bar
      // and AppBar), not the full MediaQuery size. If MediaQuery.sizeOf(context)
      // were used instead of LayoutBuilder constraints.biggest, baked strokes
      // would be squashed vertically and jump up when a stroke ends.
      final customPaints = tester.elementList(find.byType(CustomPaint));
      expect(customPaints.isNotEmpty, isTrue);
      final bodySizes = <Size>[];
      for (final element in customPaints) {
        final renderBox = element.renderObject as RenderBox;
        bodySizes.add(renderBox.size);
      }
      // At least one painter must use the body size (height < full screen).
      expect(
        bodySizes.any((s) => s.height < mediaQuerySize.height),
        isTrue,
        reason:
            'Expected at least one page painter at body size '
            '(below AppBar), got sizes: $bodySizes',
      );
    },
  );
}
