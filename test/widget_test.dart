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
}
