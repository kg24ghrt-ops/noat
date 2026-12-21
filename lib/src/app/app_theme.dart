import 'package:flutter/material.dart'; // ignore: deprecated_member_use

/// NOAT application themes.
class AppTheme {
  AppTheme._();

  static const _seedColor = Color(0xFF6D4C41);

  static ThemeData lightTheme() => ThemeData(
    useMaterial3: true,
    colorScheme: ColorScheme.fromSeed(
      seedColor: _seedColor,
      brightness: Brightness.light,
    ),
    scaffoldBackgroundColor: const Color(0xFFFCF9F0),
  );

  static ThemeData darkTheme() => ThemeData(
    useMaterial3: true,
    colorScheme: ColorScheme.fromSeed(
      seedColor: _seedColor,
      brightness: Brightness.dark,
    ),
    scaffoldBackgroundColor: const Color(0xFF2B2420),
  );
}
