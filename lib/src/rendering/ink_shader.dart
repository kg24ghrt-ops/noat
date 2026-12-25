import 'dart:ui' as ui;

/// Loads and manages the GPU ink fragment program.
///
/// The [ink.frag] shader is compiled once at build time (impellerc) and
/// shipped as an asset. [FragmentProgram.fromAsset] loads the compiled program
/// and the resulting [ui.FragmentShader] is reused across frames; only uniforms
/// are updated per paint. The shader modulates the ink color with paper-fiber
/// noise so the ink looks absorbed into the paper, and applies uniform opacity.
///
/// Because [Canvas.drawVertices] with a custom fragment shader does not receive
/// per-vertex color attributes from Flutter, the soft anti-aliased edge that
/// [StrokeBuilder] encodes in vertex alpha is preserved at bake time (finished
/// ink is cached as an image with vertex-alpha soft edges). Live strokes drawn
/// with this shader use uniform opacity, which still looks crisp and grainy.
class InkShader {
  static const String _asset = 'shaders/ink.frag';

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

  /// Loads the ink shader from the asset bundle.
  ///
  /// Safe to call multiple times; subsequent calls while a load is in flight
  /// return the result of the in-flight load once it completes.
  Future<bool> load() async {
    if (_shader != null) {
      return true;
    }
    if (_loading) {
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
      return false;
    } finally {
      _loading = false;
    }
  }

  /// The cached, reusable fragment shader, or null if not yet loaded.
  ui.FragmentShader? get shader => _shader;

  /// Applies ink color, opacity, viewport and per-segment edge uniforms to the
  /// cached shader.
  ///
  /// [color] is passed as linear 0..1 RGB. [opacity] is 0..1. [viewport] is
  /// the logical viewport size in pixels, used to scale the paper-fiber noise.
  /// [center] is the segment midpoint in pixels, [dir] is the unit vector along
  /// the segment and [halfwidth] is the stroke half width in pixels; together
  /// they reconstruct the soft anti-aliased edge in the fragment shader.
  ///
  /// Must only be called after [load] has completed and [isReady] is true.
  void applyUniforms(
    ui.Color color,
    double opacity,
    ui.Size viewport, {
    required ui.Offset center,
    required ui.Offset dir,
    required double halfwidth,
  }) {
    final s = _shader;
    if (s == null) {
      return;
    }
    s.getUniformVec3('u_color').set(color.r, color.g, color.b);
    s.getUniformFloat('u_opacity').set(opacity);
    s.getUniformVec2('u_viewport').set(viewport.width, viewport.height);
    s.getUniformVec2('u_center').set(center.dx, center.dy);
    s.getUniformVec2('u_dir').set(dir.dx, dir.dy);
    s.getUniformFloat('u_halfwidth').set(halfwidth);
  }
}
