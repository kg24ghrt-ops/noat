/// Pure statistics helpers used by the benchmark engine.
///
/// Kept free of Flutter so they are unit-testable and never ship in
/// non-PERF_HUD builds (the whole benchmark folder is conditionally compiled
/// via [bool.fromEnvironment]).
class Statistics {
  Statistics._();

  /// Arithmetic mean.
  static double mean(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    double sum = 0.0;
    for (final s in samples) {
      sum += s;
    }
    return sum / samples.length;
  }

  /// Median of samples.
  static double median(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    final sorted = List<double>.from(samples)..sort();
    final n = sorted.length;
    if (n % 2 == 1) {
      return sorted[n ~/ 2];
    }
    return (sorted[n ~/ 2 - 1] + sorted[n ~/ 2]) / 2.0;
  }

  /// p-th percentile (0..100) using nearest-rank interpolation.
  static double percentile(List<double> samples, double p) {
    if (samples.isEmpty) return 0.0;
    final sorted = List<double>.from(samples)..sort();
    final n = sorted.length;
    final rank = (p / 100.0 * (n - 1)).round().clamp(0, n - 1);
    return sorted[rank];
  }

  /// 90th percentile.
  static double p90(List<double> samples) => percentile(samples, 90);

  /// 99th percentile.
  static double p99(List<double> samples) => percentile(samples, 99);

  /// Maximum (worst) value.
  static double max(List<double> samples) {
    if (samples.isEmpty) return 0.0;
    return samples.reduce((a, b) => a > b ? a : b);
  }
}
