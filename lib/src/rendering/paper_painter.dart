import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/paper_style.dart';
import 'paper_shader.dart';

/// Renders the notebook paper surface using the GPU fragment shader.
///
/// Falls back to a flat paper color while the shader is loading or if shader
/// loading fails, so the UI never shows a blank or broken surface.
class PaperPainter extends CustomPainter {
  final PaperShader shader;
  final PaperStyleConfig style;
  final Size viewport;

  PaperPainter({
    required this.shader,
    required this.style,
    required this.viewport,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final shaderInstance = shader.shader;
    if (shaderInstance == null) {
      // Fallback: flat paper surface until the GPU shader is ready.
      canvas.drawRect(Offset.zero & size, Paint()..color = style.paperColor);
      return;
    }
    shader.applyUniforms(style, viewport);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shaderInstance);
  }

  @override
  bool shouldRepaint(covariant PaperPainter old) =>
      old.style != style || old.viewport != viewport || old.shader != shader;
}
