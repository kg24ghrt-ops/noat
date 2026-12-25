import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../features/notebook/paper_style.dart';
import 'paper_shader.dart';

/// Bakes the paper fragment shader output into a single cached image.
///
/// The shader runs only when the style or viewport actually changes. Once
/// baked, the page is drawn as one image draw, avoiding the per-pixel noise
/// and ruling passes on every frame.
class PaperCache {
  final PaperShader shader;

  ui.Image? _image;
  PaperStyleConfig? _style;
  Size? _viewport;

  /// The cached paper image, or null until baked / after clear.
  ui.Image? get image => _image;

  PaperCache({required this.shader});

  /// Bakes [style] and [viewport] into the cache image if they differ from the
  /// previous bake. Expensive; call only when style/viewport changes.
  Future<void> rebake(PaperStyleConfig style, Size viewport) async {
    if (_style == style && _viewport == viewport && _image != null) {
      return;
    }
    _disposeImage();
    _style = style;
    _viewport = viewport;

    final shaderInstance = shader.shader;
    if (shaderInstance == null) {
      return;
    }
    shader.applyUniforms(style, viewport);

    // Cap the render dimension so high-DPR devices don't bake excessively
    // large images (risking OOM on low-memory devices).
    final maxRenderDimension = 2048;
    final dpr = ui.PlatformDispatcher.instance.views.first.devicePixelRatio
        .clamp(1.0, 4.0);
    final effectiveDpr = dpr.clamp(
      1.0,
      maxRenderDimension /
          (viewport.width > viewport.height ? viewport.width : viewport.height),
    );
    final width = (viewport.width * effectiveDpr).round();
    final height = (viewport.height * effectiveDpr).round();
    if (width <= 0 || height <= 0) {
      return;
    }

    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    canvas.drawRect(Offset.zero & viewport, Paint()..shader = shaderInstance);
    final picture = recorder.endRecording();
    _image = await picture.toImage(width, height);
  }

  void clear() {
    _disposeImage();
    _style = null;
    _viewport = null;
  }

  void _disposeImage() {
    final old = _image;
    _image = null;
    old?.dispose();
  }

  /// Releases the cached image.
  void dispose() {
    clear();
  }
}
