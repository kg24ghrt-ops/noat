import 'dart:math';
import 'dart:ui';

import 'package:flutter/material.dart'; // ignore: deprecated_member_use
import 'package:flutter/scheduler.dart';

/// A frame-timing HUD shown only when `--dart-define=PERF_HUD=true`.
///
/// Collects [FrameTiming] samples via [SchedulerBinding.addTimingsCallback]
/// and reports average, 90th and 99th percentile build and raster times plus
/// the worst frame and the app version. Intended for benchmarking on a real
/// device.
class PerfHud extends StatefulWidget {
  /// The app version to display (e.g. "1.4.1+4").
  final String appVersion;

  const PerfHud({super.key, required this.appVersion});

  @override
  State<PerfHud> createState() => _PerfHudState();
}

class _PerfHudState extends State<PerfHud> {
  static const int _maxSamples = 600;

  final List<double> _buildMs = <double>[];
  final List<double> _rasterMs = <double>[];
  double _worstFrameMs = 0.0;

  /// Set to true once [dispose] has started, to prevent setState after the
  /// callback has been removed but is still executing on another frame.
  bool _disposed = false;

  @override
  void initState() {
    super.initState();
    // ignore: deprecated_member_use
    SchedulerBinding.instance.addTimingsCallback(_onTiming);
  }

  @override
  void dispose() {
    _disposed = true;
    // ignore: deprecated_member_use
    SchedulerBinding.instance.removeTimingsCallback(_onTiming);
    super.dispose();
  }

  void _onTiming(List<FrameTiming> timings) {
    if (!mounted || _disposed) return;
    for (final timing in timings) {
      final build = timing.buildDuration.inMicroseconds / 1000.0;
      final raster = timing.rasterDuration.inMicroseconds / 1000.0;
      final total = build + raster;

      _buildMs.add(build);
      _rasterMs.add(raster);
      _worstFrameMs = max(_worstFrameMs, total);
    }

    if (_buildMs.length > _maxSamples) {
      _buildMs.removeRange(0, _buildMs.length - _maxSamples);
      _rasterMs.removeRange(0, _rasterMs.length - _maxSamples);
    }

    setState(() {});
  }

  double _p90(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    final sorted = List<double>.from(samples)..sort();
    final index = (0.9 * (sorted.length - 1)).round().clamp(
      0,
      sorted.length - 1,
    );
    return sorted[index];
  }

  double _p99(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    final sorted = List<double>.from(samples)..sort();
    final index = (0.99 * (sorted.length - 1)).round().clamp(
      0,
      sorted.length - 1,
    );
    return sorted[index];
  }

  double _average(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    return samples.reduce((a, b) => a + b) / samples.length;
  }

  @override
  Widget build(BuildContext context) {
    final buildAvg = _average(_buildMs);
    final rasterAvg = _average(_rasterMs);
    return Positioned(
      top: 8,
      left: 8,
      child: Material(
        color: Colors.black.withValues(alpha: 0.75),
        borderRadius: BorderRadius.circular(8),
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text('PERF HUD', style: _kTitleStyle),
              Text('app: ${widget.appVersion}', style: _kTextStyle),
              Text(
                'build/raster ms: ${buildAvg.toStringAsFixed(1)} / ${rasterAvg.toStringAsFixed(1)}',
                style: _kTextStyle,
              ),
              Text(
                'p90/p99 build: ${_p90(_buildMs).toStringAsFixed(1)} / ${_p99(_buildMs).toStringAsFixed(1)}',
                style: _kTextStyle,
              ),
              Text(
                'p90/p99 raster: ${_p90(_rasterMs).toStringAsFixed(1)} / ${_p99(_rasterMs).toStringAsFixed(1)}',
                style: _kTextStyle,
              ),
              Text(
                'worst frame: ${_worstFrameMs.toStringAsFixed(1)} ms',
                style: _kTextStyle,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

const TextStyle _kTitleStyle = TextStyle(
  color: Colors.green,
  fontFamily: 'monospace',
  fontSize: 10,
  fontWeight: FontWeight.bold,
);

final TextStyle _kTextStyle = const TextStyle(
  color: Colors.white,
  fontFamily: 'monospace',
  fontSize: 10,
);
