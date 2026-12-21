import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/material.dart'; // ignore: deprecated_member_use

import '../../core/constants.dart';
import '../../rendering/ink_painter.dart';
import '../../rendering/paper_painter.dart';
import '../../rendering/paper_shader.dart';
import '../../storage/document_store.dart';
import '../notebook/document.dart';
import '../notebook/paper_style.dart';

/// The notebook editing surface.
///
/// Responsibilities:
///  - own the [Document] and [PaperShader]
///  - translate pointer/stylus input into [InkStroke]s
///  - coordinate the GPU paper layer and the ink layer
///  - persist the document on stroke completion and clear
class NotebookPage extends StatefulWidget {
  const NotebookPage({super.key});

  @override
  State<NotebookPage> createState() => _NotebookPageState();
}

class _NotebookPageState extends State<NotebookPage> {
  final PaperShader _paperShader = PaperShader();
  final DocumentStore _store = DocumentStore();

  Document _document = Document(
    id: 'default',
    paperStyle: PaperStyles.b5Ruled(),
  );

  InkStroke? _current;
  bool _isSaving = false;

  @override
  void initState() {
    super.initState();
    _load();
    _paperShader.load().then((_) {
      if (mounted) {
        setState(() {}); // Repaint with the GPU paper once the shader is ready.
      }
    });
  }

  @override
  void dispose() {
    _paperShader.shader?.dispose();
    super.dispose();
  }

  /// Loads the persisted document, if any.
  Future<void> _load() async {
    try {
      final loaded = await _store.load();
      if (loaded != null) {
        setState(() => _document = loaded);
      }
    } on DocumentStoreException catch (error) {
      // Never silently swallow; surface to the user via a snackbar on next
      // frame, and keep working with the in-memory document.
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Failed to load document: $error')),
        );
      }
    }
  }

  /// Persists the current document.
  Future<void> _persist() async {
    if (_isSaving) {
      return;
    }
    setState(() => _isSaving = true);
    try {
      await _store.save(_document);
    } on DocumentStoreException catch (error) {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text('Failed to save document: $error')),
        );
      }
    } finally {
      if (mounted) {
        setState(() => _isSaving = false);
      }
    }
  }

  void _startStroke(ui.Offset point, Size pageSize) {
    setState(() {
      _current = InkStroke(
        points: <ui.Offset>[point.clampToPage(pageSize)],
        width: AppConstants.defaultInkWidth,
        color: AppConstants.defaultInkColor,
      );
    });
  }

  void _addPoint(ui.Offset point, Size pageSize) {
    if (_current == null) {
      return;
    }
    setState(() {
      _current = _current!.copyWith(
        points: <ui.Offset>[..._current!.points, point.clampToPage(pageSize)],
      );
    });
  }

  void _endStroke() {
    final current = _current;
    if (current == null || current.points.length < 2) {
      setState(() => _current = null);
      return;
    }
    setState(() {
      _document = _document.withStroke(current);
      _current = null;
    });
    _persist();
  }

  void _clear() {
    setState(() {
      _document = _document.cleared();
      _current = null;
    });
    _persist();
  }

  void _setPaperStyle(PaperStyleConfig style) {
    setState(() {
      _document = _document.copyWith(paperStyle: style);
    });
    _persist();
  }

  @override
  Widget build(BuildContext context) {
    final size = MediaQuery.sizeOf(context);

    return Scaffold(
      appBar: AppBar(
        title: const Text('noat'),
        centerTitle: true,
        actions: [
          IconButton(
            icon: const Icon(Icons.brush),
            tooltip: 'Clear page',
            onPressed: _isSaving ? null : _clear,
          ),
        ],
      ),
      body: GestureDetector(
        onPanStart: (details) => _startStroke(details.localPosition, size),
        onPanUpdate: (details) => _addPoint(details.localPosition, size),
        onPanEnd: (_) => _endStroke(),
        child: Stack(
          children: [
            // GPU paper surface (cached behind its own repaint boundary).
            RepaintBoundary(
              child: CustomPaint(
                size: size,
                painter: PaperPainter(
                  shader: _paperShader,
                  style: _document.paperStyle,
                  viewport: size,
                ),
              ),
            ),
            // Ink layer on top, repaints independently as strokes are added.
            RepaintBoundary(
              child: CustomPaint(
                size: size,
                painter: InkPainter(
                  strokes: _document.strokes,
                  current: _current,
                  opacity: AppConstants.defaultInkOpacity,
                ),
              ),
            ),
            // Saving indicator.
            if (_isSaving)
              Positioned(
                bottom: 16,
                right: 16,
                child: Material(
                  color: Colors.black54,
                  borderRadius: BorderRadius.circular(8),
                  child: const Padding(
                    padding: EdgeInsets.all(8),
                    child: Text(
                      'Saving...',
                      style: TextStyle(color: Colors.white),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
      floatingActionButtonLocation: FloatingActionButtonLocation.endFloat,
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _isSaving ? null : () => _showPaperStylePicker(context),
        icon: const Icon(Icons.edit_note),
        label: const Text('Paper style'),
      ),
    );
  }

  Future<void> _showPaperStylePicker(BuildContext context) async {
    final result = await showModalBottomSheet<PaperStyleConfig>(
      context: context,
      builder: (context) => _PaperStyleSheet(document: _document),
    );
    if (result != null) {
      _setPaperStyle(result);
    }
  }
}

/// Offset clamped to the writable page bounds.
extension _PageOffset on ui.Offset {
  ui.Offset clampToPage(Size size) {
    return ui.Offset(dx.clamp(0.0, size.width), dy.clamp(0.0, size.height));
  }
}

/// Bottom sheet for selecting and tuning the paper style.
class _PaperStyleSheet extends StatelessWidget {
  const _PaperStyleSheet({required this.document});

  final Document document;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Text(
              'Paper style',
              style: TextStyle(fontSize: 18, fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 12),
            ..._styleButtons(context),
            const SizedBox(height: 12),
            Align(
              alignment: Alignment.centerRight,
              child: TextButton(
                onPressed: () => Navigator.pop(context),
                child: const Text('Done'),
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _styleButtons(BuildContext context) {
    final configs = <PaperStyleConfig>[
      PaperStyles.b5Ruled(),
      PaperStyles.ruled(),
      PaperStyles.blank(),
      PaperStyles.grid(),
    ];
    return configs
        .map(
          (config) => ListTile(
            leading: _stylePreview(config),
            title: Text(_label(config)),
            subtitle: Text(
              '${config.lineSpacing.toStringAsFixed(0)}px spacing • ${config.marginX.toStringAsFixed(0)}px margin',
              style: const TextStyle(fontSize: 12),
            ),
            selected: _same(config, document.paperStyle),
            onTap: () => Navigator.pop(context, config),
          ),
        )
        .toList();
  }

  Widget _stylePreview(PaperStyleConfig config) {
    return SizedBox(
      width: 44,
      height: 28,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: config.paperColor,
          border: Border.all(color: config.ruleColor.withValues(alpha: 0.5)),
          borderRadius: BorderRadius.circular(4),
        ),
      ),
    );
  }

  String _label(PaperStyleConfig config) {
    switch (config.style) {
      case PaperStyle.blank:
        return 'Blank';
      case PaperStyle.ruled:
        return config == PaperStyles.b5Ruled() ? 'B5 Ruled' : 'Ruled';
      case PaperStyle.grid:
        return 'Grid';
    }
  }

  bool _same(PaperStyleConfig a, PaperStyleConfig b) =>
      a.style == b.style &&
      a.lineSpacing == b.lineSpacing &&
      a.marginX == b.marginX;
}
