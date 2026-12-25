import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../features/notebook/document.dart';
import '../core/constants.dart';

/// Encodes [document] to JSON. Top-level so it can be run via [compute] off
/// the UI thread without capturing the store or its directory.
String encodeDocument(Document document) => jsonEncode(document.toJson());

/// Persists [Document] instances as JSON on the local filesystem.
///
/// The implementation is dependency-free (dart:io only). On mobile the
/// directory defaults to the application's current working directory, which is
/// private to the app and persists across restarts. For production use on
/// Android/iOS, wire this to `path_provider`'s application documents directory
/// by providing [directory] when constructing [DocumentStore].
class DocumentStore {
  /// The document file name.
  static const String fileName = AppConstants.documentFileName;

  final Directory _directory;

  /// Creates a store that writes to [directory]. Defaults to the current
  /// working directory.
  DocumentStore({Directory? directory})
    : _directory = directory ?? Directory.current;

  /// The full path to the document file.
  File get _documentFile => File('${_directory.path}/$fileName');

  /// Ensures the storage directory exists.
  Future<void> _ensureDirectory() async {
    if (!await _directory.exists()) {
      await _directory.create(recursive: true);
    }
  }

  /// Saves [document] to disk.
  ///
  /// Throws if the file cannot be written; callers must handle the error.
  Future<void> save(Document document) async {
    await _ensureDirectory();
    final json = jsonEncode(document.toJson());
    await _documentFile.writeAsString(json, mode: FileMode.write);
  }

  /// Like [save], but performs the expensive [jsonEncode] on a background
  /// isolate via [compute] so the UI thread is not blocked while encoding a
  /// large document. The file write itself stays on this isolate.
  Future<void> saveOffUiThread(Document document) async {
    final json = await compute(encodeDocument, document);
    await _ensureDirectory();
    await _documentFile.writeAsString(json, mode: FileMode.write);
  }

  /// Loads the persisted document, or null if none exists or the file is
  /// unreadable.
  ///
  /// A corrupt document is treated as load failure and reported via the
  /// returned [Future.error] rather than silently replaced.
  Future<Document?> load() async {
    await _ensureDirectory();
    final file = _documentFile;
    if (!await file.exists()) {
      return null;
    }
    final String contents;
    try {
      contents = await file.readAsString();
    } on FileSystemException catch (error) {
      throw DocumentStoreException('Failed to read document: $error', error);
    }
    if (contents.isEmpty) {
      return null;
    }
    try {
      final decoded = jsonDecode(contents) as Map<String, dynamic>;
      return Document.fromJson(decoded);
    } on FormatException catch (error) {
      throw DocumentStoreException('Corrupt document: $error', error);
    } on TypeError catch (error) {
      throw DocumentStoreException('Corrupt document structure: $error', error);
    } on RangeError catch (error) {
      throw DocumentStoreException('Corrupt document: $error', error);
    } on ArgumentError catch (error) {
      throw DocumentStoreException('Corrupt document: $error', error);
    }
  }

  /// Deletes the persisted document if present.
  Future<void> delete() async {
    final file = _documentFile;
    if (await file.exists()) {
      await file.delete();
    }
  }
}

/// Thrown by [DocumentStore] on persistence failures.
class DocumentStoreException implements Exception {
  final String message;
  final Object? cause;
  DocumentStoreException(this.message, [this.cause]);

  @override
  String toString() =>
      'DocumentStoreException: $message${cause == null ? '' : ' (cause: $cause)'}';
}
