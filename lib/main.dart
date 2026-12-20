import 'dart:ui' as ui;

// The decoupled `package:material_ui` replacement is NOT available in the
// installed Flutter 3.50.3 stable SDK (only `package:flutter/material.dart`
// ships), so that import is retained. Migrating would break compilation and
// add no value; the deprecation is acknowledged and suppressed below.
import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter/rendering.dart';

void main() {
  runApp(const NoatApp());
}

class NoatApp extends StatelessWidget {
  const NoatApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'noat',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(useMaterial3: true, colorSchemeSeed: const Color(0xFF6D4C41)),
      home: const NotebookPage(),
    );
  }
}

class NotebookPage extends StatefulWidget {
  const NotebookPage({super.key});

  @override
  State<NotebookPage> createState() => _NotebookPageState();
}

class _NotebookPageState extends State<NotebookPage> {
  final GlobalKey _paperKey = GlobalKey();
  final GlobalKey _inkKey = GlobalKey();

  final List<List<Offset>> _strokes = <List<Offset>>[];
  List<Offset>? _current;

  // Paper appearance
  double _lineSpacing = 30.0;
  double _marginX = 56.0;
  double _holeRadius = 10.0;
  double _crease = 0.5;
  double _edge = 0.5;
  bool _panelOpen = false;

  // Ink appearance
  double _inkOpacity = 0.85;
  double _inkSize = 3.0;

  void _repaintPaper() {
    final boundary =
        _paperKey.currentContext?.findRenderObject() as RenderRepaintBoundary?;
    boundary?.markNeedsPaint();
  }

  void _onPanUpdate(DragUpdateDetails details, Size size) {
    setState(() {
      _current ??= <Offset>[];
      final p = details.localPosition;
      _current!.add(Offset(
        p.dx.clamp(0.0, size.width),
        p.dy.clamp(0.0, size.height),
      ));
    });
  }

  void _onPanEnd(DragEndDetails _) {
    setState(() {
      if (_current != null && _current!.isNotEmpty) {
        _strokes.add(List<Offset>.unmodifiable(_current!));
      }
      _current = null;
    });
  }

  void _clearStrokes() {
    setState(() {
      _strokes.clear();
      _current = null;
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('noat \u2014 ruled notebook paper'),
        centerTitle: true,
      ),
      body: LayoutBuilder(
        builder: (context, constraints) {
          final size = constraints.biggest;
          return Stack(
            children: [
              // Static paper surface \u2014 cached behind a repaint boundary.
              RepaintBoundary(
                key: _paperKey,
                child: CustomPaint(
                  size: size,
                  isComplex: true,
                  willChange: false,
                  painter: PaperPainter(
                    lineSpacing: _lineSpacing,
                    marginX: _marginX,
                    holeRadius: _holeRadius,
                    crease: _crease,
                    edge: _edge,
                  ),
                ),
              ),
              // Interactive ink stroke layer \u2014 repaints as strokes are added.
              RepaintBoundary(
                key: _inkKey,
                child: GestureDetector(
                  onPanUpdate: (details) => _onPanUpdate(details, size),
                  onPanEnd: _onPanEnd,
                  child: CustomPaint(
                    size: size,
                    isComplex: true,
                    willChange: true,
                    painter: InkPainter(
                      strokes: _strokes,
                      current: _current,
                      opacity: _inkOpacity,
                      width: _inkSize,
                    ),
                  ),
                ),
              ),
              // Collapsible debug sliders.
              Positioned(
                top: 16,
                left: 16,
                right: 16,
                child: Card(
                  child: ExpansionPanelList(
                    expansionCallback: (int i, bool b) =>
                        setState(() => _panelOpen = !b),
                    children: [
                      ExpansionPanel(
                        headerBuilder: (_, bool expanded) => ListTile(
                          title: const Text('Debug controls'),
                          subtitle: Text(expanded
                              ? 'Tune paper & ink \u2014 RepaintBoundary caches the paper'
                              : 'Tap to expand'),
                        ),
                        body: Padding(
                          padding: const EdgeInsets.all(16),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              _slider('Ruled line spacing', _lineSpacing, 16, 48,
                                  (v) => setState(() => _lineSpacing = v)),
                              _slider('Margin x position', _marginX, 32, 96,
                                  (v) {
                                setState(() => _marginX = v);
                                _repaintPaper();
                              }),
                              _slider('Hole radius', _holeRadius, 4, 20,
                                  (v) => setState(() => _holeRadius = v)),
                              _slider('Crease intensity', _crease, 0, 1,
                                  (v) {
                                setState(() => _crease = v);
                                _repaintPaper();
                              }, divisions: 20),
                              _slider('Edge darkening', _edge, 0, 1,
                                  (v) {
                                setState(() => _edge = v);
                                _repaintPaper();
                              }, divisions: 20),
                              _slider('Ink opacity', _inkOpacity, 0.1, 1.0,
                                  (v) => setState(() => _inkOpacity = v),
                                  divisions: 18),
                              _slider('Ink width', _inkSize, 1, 8,
                                  (v) => setState(() => _inkSize = v),
                                  divisions: 14),
                              const SizedBox(height: 8),
                              Align(
                                alignment: Alignment.centerRight,
                                child: TextButton(
                                  onPressed: _clearStrokes,
                                  child: const Text('Clear strokes'),
                                ),
                              ),
                            ],
                          ),
                        ),
                        isExpanded: _panelOpen,
                      ),
                    ],
                  ),
                ),
              ),
            ],
          );
        },
      ),
      floatingActionButton: FloatingActionButton(
        onPressed: _clearStrokes,
        tooltip: 'Clear ink strokes',
        child: const Icon(Icons.brush),
      ),
    );
  }

  Widget _slider(String label, double value, double min, double max,
      ValueChanged<double> onChanged, {int? divisions}) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              Text(label),
              Text(value.toStringAsFixed(1)),
            ],
          ),
          Slider(
            value: value.clamp(min, max),
            min: min,
            max: max,
            divisions: divisions,
            onChanged: onChanged,
          ),
        ],
      ),
    );
  }
}

class PaperPainter extends CustomPainter {
  final double lineSpacing;
  final double marginX;
  final double holeRadius;
  final double crease;
  final double edge;
  PaperPainter({
    required this.lineSpacing,
    required this.marginX,
    required this.holeRadius,
    required this.crease,
    required this.edge,
  });

  @override
  void paint(Canvas canvas, Size size) {
    // Paper base.
    canvas.drawRect(
      Offset.zero & size,
      Paint()..color = const Color(0xFFFDF6E8),
    );

    // Ruled lines.
    final rule = Paint()
      ..color = const Color(0xFF93A3D8)
      ..strokeWidth = 1.0;
    double y = 48.0;
    while (y < size.height) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), rule);
      y += lineSpacing;
    }

    // Red margin line.
    canvas.drawLine(
      Offset(marginX, 0),
      Offset(marginX, size.height),
      Paint()..color = Colors.red..strokeWidth = 2.0,
    );

    // Punched binder holes (dst-out cuts through the paper).
    final holes = <Offset>[
      Offset(0.18 * size.width, 0.10 * size.height),
      Offset(0.18 * size.width, 0.50 * size.height),
      Offset(0.18 * size.width, 0.90 * size.height),
    ];
    final holePaint = Paint()..blendMode = BlendMode.dstOut;
    for (final c in holes) {
      canvas.drawCircle(c, holeRadius, holePaint..color = Colors.transparent);
    }

    // Crease band.
    canvas.drawRect(
      Rect.fromLTRB(size.width * 0.66, 0, size.width * 0.74, size.height),
      Paint()
        ..color = Colors.black.withValues(alpha: 0.07 * crease),
    );

    // Edge lighting / vignette.
    canvas.drawRect(
      Offset.zero & size,
      Paint()
        ..shader = ui.Gradient.radial(
          Offset(size.width / 2, size.height / 2),
          size.width * 0.62,
          <Color>[
            Colors.transparent,
            Colors.black.withValues(alpha: 0.12 * edge),
          ],
        ),
    );
  }

  @override
  bool shouldRepaint(covariant PaperPainter old) =>
      old.lineSpacing != lineSpacing ||
      old.marginX != marginX ||
      old.holeRadius != holeRadius ||
      old.crease != crease ||
      old.edge != edge;
}

class InkPainter extends CustomPainter {
  final List<List<Offset>> strokes;
  final List<Offset>? current;
  final double opacity;
  final double width;
  InkPainter({
    required this.strokes,
    required this.current,
    required this.opacity,
    required this.width,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final ink = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..strokeWidth = width
      ..blendMode = BlendMode.srcOver;

    final glow = Paint()
      ..color = const Color(0xFF1A2E4A).withValues(alpha: opacity * 0.25)
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..strokeWidth = width + 2
      ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4)
      ..blendMode = BlendMode.srcOver;

    for (final stroke in strokes) {
      if (stroke.length < 2) continue;
      canvas.drawPoints(ui.PointMode.polygon, stroke, glow);
      canvas.drawPoints(ui.PointMode.polygon, stroke, ink);
    }
    if (current != null && current!.length >= 2) {
      canvas.drawPoints(ui.PointMode.polygon, current!, glow);
      canvas.drawPoints(ui.PointMode.polygon, current!, ink);
    }
  }

  @override
  bool shouldRepaint(covariant InkPainter old) =>
      old.strokes != strokes ||
      old.current != current ||
      old.opacity != opacity ||
      old.width != width;
}
