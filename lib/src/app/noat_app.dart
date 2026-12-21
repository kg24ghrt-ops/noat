import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/notebook_page.dart';
import '../app/app_theme.dart';

/// NOAT application root.
///
/// Handles entry, theming, and top-level navigation. The notebook page is the
/// single home route for the MVP.
class NoatApp extends StatelessWidget {
  const NoatApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'noat',
      debugShowCheckedModeBanner: false,
      theme: AppTheme.lightTheme(),
      darkTheme: AppTheme.darkTheme(),
      themeMode: ThemeMode.system,
      home: const NotebookPage(),
    );
  }
}
