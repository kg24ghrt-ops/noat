// The decoupled `package:material_ui` replacement is NOT available in the
// installed Flutter 3.50.3 stable SDK, so `package:flutter/material.dart` is
// retained. Migrating would break compilation; the deprecation is acknowledged
// and suppressed below.
// ignore: deprecated_member_use
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:noat/main.dart';

void main() {
  testWidgets('noat app smoke test', (WidgetTester tester) async {
    await tester.pumpWidget(const NoatApp());
    expect(find.text('noat \u2014 ruled notebook paper'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.brush));
    await tester.pump();
  });
}
