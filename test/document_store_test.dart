import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import 'package:noat/src/features/notebook/document.dart';
import 'package:noat/src/features/notebook/paper_style.dart';
import 'package:noat/src/storage/document_store.dart';

void main() {
  group('DocumentStore', () {
    late Directory tempDir;

    setUp(() async {
      tempDir = Directory('${Directory.current.path}/.noat_test_store');
      if (await tempDir.exists()) {
        await tempDir.delete(recursive: true);
      }
    });

    tearDown(() async {
      if (await tempDir.exists()) {
        await tempDir.delete(recursive: true);
      }
    });

    test('save then load round-trips a document', () async {
      final store = DocumentStore(directory: tempDir);
      final stroke = InkStroke(
        points: <Offset>[Offset(10, 20), Offset(30, 40)],
      );
      final document = Document(
        id: 'doc-1',
        strokes: <InkStroke>[stroke],
        paperStyle: PaperStyles.b5Ruled(),
      );

      await store.save(document);
      final loaded = await store.load();

      expect(loaded, isNotNull);
      expect(loaded!.id, 'doc-1');
      expect(loaded.strokes.length, 1);
      expect(loaded.strokes.first.points, <Offset>[
        Offset(10, 20),
        Offset(30, 40),
      ]);
      expect(loaded.paperStyle.style, PaperStyle.ruled);
    });

    test('load returns null when no document exists', () async {
      final store = DocumentStore(directory: tempDir);
      expect(await store.load(), isNull);
    });

    test(
      'load throws DocumentStoreException for corrupt style index',
      () async {
        final store = DocumentStore(directory: tempDir);
        await tempDir.create(recursive: true);
        final file = File('${tempDir.path}/${DocumentStore.fileName}');
        await file.writeAsString(
          jsonEncode({
            'id': 'd',
            'paperStyle': {'style': 99},
            'strokes': [],
          }),
        );
        expect(() => store.load(), throwsA(isA<DocumentStoreException>()));
      },
    );

    test('delete removes the document', () async {
      final store = DocumentStore(directory: tempDir);
      final stroke = InkStroke(points: <Offset>[Offset(1, 2)]);
      final document = Document(
        id: 'd',
        strokes: <InkStroke>[stroke],
        paperStyle: PaperStyles.blank(),
      );
      await store.save(document);
      expect(await store.load(), isNotNull);
      await store.delete();
      expect(await store.load(), isNull);
    });

    test('creates the directory if missing', () async {
      if (await tempDir.exists()) {
        await tempDir.delete(recursive: true);
      }
      final store = DocumentStore(directory: tempDir);
      await store.save(Document(id: 'd', paperStyle: PaperStyles.blank()));
      expect(await tempDir.exists(), isTrue);
    });
  });
}
