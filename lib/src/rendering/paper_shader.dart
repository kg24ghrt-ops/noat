
import 'dart:ui' as ui;

import '../features/notebook/paper_style.dart';

/// Loads and manages the GPU notebook paper fragment program.
///
/// The shader is compiled once at build time (impellerc) and shipped as an
/// asset. [FragmentProgram.fromAsset] loads the compiled program and the
/// resulting [ui.FragmentShader] is reused across frames; only uniforms are
/// updated per paint, avoiding per-frame shader recompilation and uniform
/// buffer re-allocation.
class PaperShader {
  static const String _asset = 'shaders/notebook_paper.frag';

  ui.FragmentProgram? _program;
  ui.FragmentShader? _shader;
  bool _loading = false;
  Object? _loadError;

  /// Whether the program has finished loading successfully.
  bool get isReady => _shader != null;

  /// Whether loading failed.
  bool get isFailed => _loadError != null;

  /// Whether a load is currently in flight.
  bool get isLoading => _loading;

  /// The last load error, if any.
  Object? get loadError => _loadError;

  /// Loads the paper shader from the asset bundle.
  ///
  /// Safe to call multiple times; subsequent calls while a load is in flight
  /// return the result of the in-flight load once it completes.
  Future<bool> load() async {
    if (_shader != null) {
      return true;
    }
    if (_loading) {
      // A load is already in flight; await its completion without starting a
      // second compilation.
      while (_loading) {
        await Future.delayed(const Duration(milliseconds: 5));
      }
      return _shader != null;
    }
    _loading = true;
    try {
      _program = await ui.FragmentProgram.fromAsset(_asset);
      _shader = _program!.fragmentShader();
      _loadError = null;
      return true;
    } on Object catch (error) {
      _loadError = error;
      // The error is retained in [loadError] so the UI can render a fallback
      // instead of silently swallowing the failure.
      return false;
    } finally {
      _loading = false;
    }
  }

  /// The cached, reusable fragment shader, or null if not yet loaded.
  ui.FragmentShader? get shader => _shader;

  /// Applies paper style and viewport uniforms to the cached shader.
  ///
  /// Must only be called after [load] has completed and [isReady] is true.
  void applyUniforms(PaperStyleConfig style, ui.Size viewport) {
    final s = _shader;
    if (s == null) {
      return;
    }
    s.getUniformVec2('u_viewport').set(viewport.width, viewport.height);
    s.getUniformFloat('u_line_spacing').set(style.lineSpacing);
    s.getUniformFloat('u_margin_x').set(style.marginX);
    s.getUniformFloat('u_style').set(style.style.index.toDouble());
    s.getUniformFloat('u_grain').set(style.grain.clamp(0.0, 1.0));
    s.getUniformFloat('u_crease').set(style.crease.clamp(0.0, 1.0));
    s.getUniformFloat('u_edge').set(style.edge.clamp(0.0, 1.0));
    s.getUniformVec3('u_paper_color').set(
      style.paperColor.r,
      style.paperColor.g,
      style.paperColor.b,
    );
    s.getUniformVec3('u_rule_color').set(
      style.ruleColor.r,
      style.ruleColor.g,
      style.ruleColor.b,
    );
    s.getUniformVec3('u_margin_color').set(
      style.marginColor.r,
      style.marginColor.g,
      style.marginColor.b,
    );
  }
}
