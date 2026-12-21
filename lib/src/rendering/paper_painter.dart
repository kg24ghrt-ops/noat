import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/paper_style.dart';
import 'paper_cache.dart';
import 'paper_shader.dart';

/// Renders the notebook paper surface.
///
/// The paper is baked into a cached image by [PaperCache] and drawn as a
/// single image, so the fragment shader does not re-run every frame for a
/// page that has not changed. Falls back to live shader drawing (or a flat
/// color while the shader loads) until the cache is ready.
class PaperPainter extends CustomPainter {
  final PaperCache cache;
  final PaperShader shader;
  final PaperStyleConfig style;
  final Size viewport;

  PaperPainter({
    required this.cache,
    required this.shader,
    required this.style,
    required this.viewport,
  });

  @override
  void paint(Canvas canvas, Size size) {
    // Cached paper image: one draw, no per-pixel shader work.
    final image = cache.image;
    if (image != null) {
      canvas.drawImage(image, Offset.zero, Paint());
      return;
    }
    // Fallback: live shader while the cache is being baked.
    final shaderInstance = shader.shader;
    if (shaderInstance == null) {
      canvas.drawRect(Offset.zero & size, Paint()..color = style.paperColor);
      return;
    }
    shader.applyUniforms(style, viewport);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shaderInstance);
  }

  @override
  bool shouldRepaint(covariant PaperPainter old) =>
      old.cache.image != cache.image ||
      old.style != style ||
      old.viewport != viewport ||
      old.shader != shader;
}
