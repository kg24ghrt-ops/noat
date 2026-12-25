import 'dart:convert';

import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter/services.dart';

import '../features/notebook/document.dart';
import 'benchmark_models.dart';
import 'seeded_strokes.dart';

/// On-screen instructions for a fair benchmark test.
///
/// Dismissible and positioned so it never overlaps the HUD.
class BenchmarkInstructions extends StatefulWidget {
  const BenchmarkInstructions({super.key});

  @override
  State<BenchmarkInstructions> createState() => _BenchmarkInstructionsState();
}

class _BenchmarkInstructionsState extends State<BenchmarkInstructions> {
  bool _dismissed = false;

  @override
  Widget build(BuildContext context) {
    if (_dismissed) return const SizedBox.shrink();
    return Positioned(
      bottom: 8,
      right: 8,
      child: GestureDetector(
        onTap: () => setState(() => _dismissed = true),
        child: Container(
          padding: const EdgeInsets.all(12),
          color: Colors.black.withValues(alpha: 0.85),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  const Text(
                    'Fair test instructions',
                    style: TextStyle(
                      color: Colors.yellow,
                      fontWeight: FontWeight.bold,
                      fontFamily: 'monospace',
                      fontSize: 11,
                    ),
                  ),
                  const Spacer(),
                  const Icon(Icons.close, color: Colors.white, size: 16),
                ],
              ),
              const SizedBox(height: 6),
              _line('Same battery level each run'),
              _line('Battery saver OFF'),
              _line('Screen brightness fixed'),
              _line('No other apps running'),
              _line('Same performance mode each time'),
              const SizedBox(height: 6),
              const Text(
                'Tap to dismiss',
                style: TextStyle(
                  color: Colors.white54,
                  fontFamily: 'monospace',
                  fontSize: 9,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _line(String text) => Padding(
    padding: const EdgeInsets.only(top: 2),
    child: Text(
      '• $text',
      style: const TextStyle(
        color: Colors.white,
        fontFamily: 'monospace',
        fontSize: 10,
      ),
    ),
  );
}

/// Results table with green (within budget) / red (over budget) cells.
class BenchmarkResultsTable extends StatelessWidget {
  final List<ScenarioResult> scenarios;

  const BenchmarkResultsTable({super.key, required this.scenarios});

  @override
  Widget build(BuildContext context) {
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text(
          'Benchmark results (ms)',
          style: TextStyle(
            color: Colors.cyan,
            fontWeight: FontWeight.bold,
            fontFamily: 'monospace',
            fontSize: 11,
          ),
        ),
        const SizedBox(height: 6),
        ...scenarios.map((s) => _row(s)),
      ],
    );
  }

  Widget _row(ScenarioResult s) {
    final within = s.withinBudget;
    return Padding(
      padding: const EdgeInsets.only(top: 3),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 150,
            child: Text(
              '${s.index + 1}. ${s.name}',
              style: const TextStyle(
                color: Colors.white,
                fontFamily: 'monospace',
                fontSize: 10,
              ),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          const SizedBox(width: 6),
          _cell('avg ${s.frameAvg.toStringAsFixed(1)}', within),
          _cell('p90 ${s.frameP90.toStringAsFixed(1)}', within),
          _cell('p99 ${s.frameP99.toStringAsFixed(1)}', within),
          _cell('worst ${s.frameWorst.toStringAsFixed(1)}', within),
          _cell('jank ${s.jankPercent.toStringAsFixed(0)}%', within),
        ],
      ),
    );
  }

  Widget _cell(String text, bool ok) => Text(
    text,
    style: TextStyle(
      color: ok ? Colors.green : Colors.red,
      fontFamily: 'monospace',
      fontSize: 10,
    ),
  );
}

/// Compare view: paste/load a previous JSON and show per-metric change.
class BenchmarkCompareView extends StatefulWidget {
  const BenchmarkCompareView({super.key});

  @override
  State<BenchmarkCompareView> createState() => _BenchmarkCompareViewState();
}

class _BenchmarkCompareViewState extends State<BenchmarkCompareView> {
  final _controller = TextEditingController();
  BenchmarkResult? _baseline;
  BenchmarkResult? _current;
  String? _error;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text(
            'Compare builds',
            style: TextStyle(
              color: Colors.cyan,
              fontWeight: FontWeight.bold,
              fontFamily: 'monospace',
              fontSize: 13,
            ),
          ),
          const SizedBox(height: 8),
          const Text(
            'Paste a previous benchmark JSON (baseline), then run the benchmark '
            'again and paste the new JSON (current). Metrics more than 10% '
            'worse are flagged as regressions.',
            style: TextStyle(
              color: Colors.white70,
              fontFamily: 'monospace',
              fontSize: 10,
            ),
          ),
          const SizedBox(height: 8),
          TextField(
            controller: _controller,
            maxLines: 4,
            style: const TextStyle(
              color: Colors.white,
              fontFamily: 'monospace',
              fontSize: 9,
            ),
            decoration: InputDecoration(
              hintText: 'Paste baseline JSON here...',
              hintStyle: const TextStyle(color: Colors.white54, fontSize: 9),
              filled: true,
              fillColor: Colors.black.withValues(alpha: 0.5),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(6),
                borderSide: BorderSide.none,
              ),
            ),
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              ElevatedButton(
                onPressed: _loadBaseline,
                child: const Text('Load baseline'),
              ),
              const SizedBox(width: 8),
              ElevatedButton(
                onPressed: _loadCurrent,
                child: const Text('Load current'),
              ),
            ],
          ),
          if (_error != null) ...[
            const SizedBox(height: 6),
            Text(
              _error!,
              style: const TextStyle(
                color: Colors.red,
                fontFamily: 'monospace',
                fontSize: 10,
              ),
            ),
          ],
          if (_baseline != null && _current != null) ...[
            const SizedBox(height: 10),
            const Divider(color: Colors.white24),
            ..._compareRows(),
          ],
        ],
      ),
    );
  }

  void _loadBaseline() {
    final parsed = _tryParse(_controller.text);
    if (parsed == null) {
      setState(() => _error = 'Invalid JSON');
      return;
    }
    setState(() {
      _baseline = parsed;
      _error = null;
    });
  }

  void _loadCurrent() {
    final parsed = _tryParse(_controller.text);
    if (parsed == null) {
      setState(() => _error = 'Invalid JSON');
      return;
    }
    setState(() {
      _current = parsed;
      _error = null;
    });
  }

  BenchmarkResult? _tryParse(String text) {
    try {
      final decoded = jsonDecode(text) as Map<String, dynamic>;
      return BenchmarkResult.fromJson(decoded);
    } on Object {
      return null;
    }
  }

  List<Widget> _compareRows() {
    final rows = <Widget>[];
    rows.add(
      const Text(
        'Change vs baseline (red = >10% worse / regression)',
        style: TextStyle(
          color: Colors.yellow,
          fontWeight: FontWeight.bold,
          fontFamily: 'monospace',
          fontSize: 10,
        ),
      ),
    );
    rows.add(const SizedBox(height: 6));

    final baseByName = <String, ScenarioResult>{};
    for (final s in _baseline!.scenarios) {
      baseByName[s.name] = s;
    }

    for (final current in _current!.scenarios) {
      final base = baseByName[current.name];
      if (base == null) continue;

      final frameChange = _pctChange(base.frameAvg, current.frameAvg);
      final p99Change = _pctChange(base.frameP99, current.frameP99);
      final jankChange = _pctChange(
        base.jankCount.toDouble(),
        current.jankCount.toDouble(),
      );
      final bakeChange = _pctChange(base.bakeTimeMs, current.bakeTimeMs);

      bool regression = false;
      if (frameChange != null && frameChange > 10) regression = true;
      if (p99Change != null && p99Change > 10) regression = true;
      if (jankChange != null && jankChange > 10) regression = true;

      rows.add(
        Padding(
          padding: const EdgeInsets.only(top: 3),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              SizedBox(
                width: 150,
                child: Text(
                  current.name,
                  style: TextStyle(
                    color: regression ? Colors.red : Colors.white,
                    fontFamily: 'monospace',
                    fontSize: 10,
                  ),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              const SizedBox(width: 6),
              _compareCell('avg ${_fmt(frameChange)}%', regression),
              _compareCell('p99 ${_fmt(p99Change)}%', regression),
              _compareCell('jank ${_fmt(jankChange)}%', regression),
              _compareCell('bake ${_fmt(bakeChange)}%', regression),
            ],
          ),
        ),
      );
    }
    return rows;
  }

  double? _pctChange(double? base, double? current) {
    if (base == null || current == null || base == 0) return null;
    return ((current - base) / base) * 100.0;
  }

  String _fmt(double? v) => v == null ? 'n/a' : v.toStringAsFixed(1);

  Widget _compareCell(String text, bool regression) => Text(
    text,
    style: TextStyle(
      color: regression ? Colors.red : Colors.green,
      fontFamily: 'monospace',
      fontSize: 10,
    ),
  );
}

/// Save-look: renders a fixed seeded scene to an image and shows it.
class BenchmarkSaveLook extends StatefulWidget {
  final Future<Uint8List> Function(List<InkStroke>, Size) renderSceneBytes;

  const BenchmarkSaveLook({super.key, required this.renderSceneBytes});

  @override
  State<BenchmarkSaveLook> createState() => _BenchmarkSaveLookState();
}

class _BenchmarkSaveLookState extends State<BenchmarkSaveLook> {
  Uint8List? _lookBytes;
  bool _rendering = false;

  @override
  Widget build(BuildContext context) {
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Text(
          'Save look (fixed seeded scene)',
          style: TextStyle(
            color: Colors.cyan,
            fontWeight: FontWeight.bold,
            fontFamily: 'monospace',
            fontSize: 11,
          ),
        ),
        const SizedBox(height: 6),
        ElevatedButton(
          onPressed: _rendering ? null : _render,
          child: const Text('Render look'),
        ),
        if (_rendering)
          const Padding(
            padding: EdgeInsets.only(top: 6),
            child: Text(
              'Rendering...',
              style: TextStyle(
                color: Colors.white70,
                fontFamily: 'monospace',
                fontSize: 10,
              ),
            ),
          ),
        if (_lookBytes != null) ...[
          const SizedBox(height: 8),
          Container(
            width: 200,
            height: 200,
            color: Colors.black.withValues(alpha: 0.5),
            child: Image.memory(_lookBytes!, fit: BoxFit.contain),
          ),
        ],
      ],
    );
  }

  Future<void> _render() async {
    final gen = SeededStrokes(7);
    final strokes = <InkStroke>[
      ...gen.manyStrokes(
        count: 300,
        pointsPerStroke: 12,
        origin: const Offset(40, 100),
      ),
      InkStroke(
        points: gen.longStroke(
          pointCount: 2000,
          origin: const Offset(40, 400),
          stepX: 0.6,
        ),
        width: 4.0,
      ),
    ];
    setState(() {
      _rendering = true;
      _lookBytes = null;
    });
    try {
      final bytes = await widget.renderSceneBytes(
        strokes,
        const Size(200, 200),
      );
      if (mounted) {
        setState(() {
          _lookBytes = bytes;
          _rendering = false;
        });
      }
    } on Object catch (e) {
      if (mounted) {
        setState(() => _rendering = false);
      }
      debugPrint('save look render failed: $e');
    }
  }
}

/// Copy-results helper: copies JSON to clipboard and debugPrints it.
class BenchmarkCopyResults {
  BenchmarkCopyResults._();

  static void copyAndPrint(BenchmarkResult result) {
    final json = result.toJsonString();
    debugPrint(json);
    Clipboard.setData(ClipboardData(text: json));
  }
}
