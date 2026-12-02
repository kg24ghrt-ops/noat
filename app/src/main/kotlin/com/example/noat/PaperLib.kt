package com.example.noat

import android.content.res.AssetManager
import android.view.Surface

/**
 * Kotlin wrapper for the native Vulkan paper rendering engine JNI API.
 *
 * This is the authoritative JNI interface. All native calls go through here.
 *
 * Thread safety:
 * - All methods must be called from the UI thread unless otherwise noted.
 * - JNI calls are synchronous and may take several milliseconds.
 * - Do not call from render loop or background threads without synchronization.
 */
class PaperLib {
    // ---- Lifecycle ----
    external fun paperInitWithSurface(surface: Surface): Boolean
    external fun paperResize(width: Int, height: Int): Unit
    external fun paperRenderFrame(): Unit
    /** Advances the caret blink clock; returns true if the caret is currently visible. */
    external fun paperCaretUpdate(dtSeconds: Float): Boolean
    external fun paperShutdown(): Unit
    external fun paperGetInfo(): String

    // ---- Asset management ----
    external fun paperSetAssetManager(assetManager: AssetManager): Unit

    // ---- Quality / Lighting / Material ----
    external fun paperSetQuality(quality: Int): Unit
    external fun paperSetLight(
        dirX: Float, dirY: Float, dirZ: Float,
        colorR: Float, colorG: Float, colorB: Float,
        intensity: Float, ambient: Float,
        envR: Float, envG: Float, envB: Float, envIntensity: Float
    ): Unit
    external fun paperSetMaterial(
        paperType: Int,
        r: Float, g: Float, b: Float,
        roughness: Float,
        specularStrength: Float, specularRoughness: Float,
        fiberStrength: Float, grainScale: Float, thickness: Float
    ): Unit
    external fun paperSetSize(sizeId: String): Unit

    // ---- Text (handwriting) GPU pipeline ----
    external fun paperTextPrepareAtlas(
        glyphIds: IntArray, ppem: Float, supersample: Int, fontName: String
    ): String
    external fun paperTextSetAtlas(): Boolean
    external fun paperTextUploadInstances(instances: FloatArray, count: Int): Unit
    external fun paperTextClearInstances(): Unit

    // ---- Text editing: Snapshot-based API (primary) ----
    /**
     * Sets the complete editor state from an immutable snapshot.
     *
     * This is the primary text editing API. The Android Editable buffer is
     * authoritative; native state follows this snapshot.
     *
     * @param text Full document text (UTF-16 Java String, converted to UTF-8).
     * @param selectionStartUtf16 Selection anchor in UTF-16 code units.
     * @param selectionEndUtf16 Selection focus in UTF-16 code units.
     * @param composingStartUtf16 Composing region start in UTF-16 code units, or -1.
     * @param composingEndUtf16 Composing region end in UTF-16 code units, or -1.
     * @param revision Monotonically increasing revision number.
     * @return true on success, false on validation failure.
     */
    external fun paperTextSetEditorSnapshot(
        text: String,
        selectionStartUtf16: Int,
        selectionEndUtf16: Int,
        composingStartUtf16: Int,
        composingEndUtf16: Int,
        revision: Long
    ): Boolean

    // ---- Text editing: Legacy incremental API (deprecated, for compatibility) ----
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextInsert(text: String): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextBackspace(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextEnter(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveLeft(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveRight(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveUp(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveDown(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveToLineStart(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextMoveToLineEnd(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextSetCursor(clusterIndex: Int): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextSetComposing(text: String): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextClearComposing(): Unit
    @Deprecated("Use paperTextSetEditorSnapshot", ReplaceWith("paperTextSetEditorSnapshot(...)"))
    external fun paperTextDeleteForward(): Unit

    // ---- Text queries (for synchronization) ----
    external fun paperTextGetDocument(): String
    external fun paperTextGetCursorCluster(): Int
    external fun paperTextGetCursorX(): Float
    external fun paperTextGetCursorY(): Float
    external fun paperTextGetCursorLine(): Int

    // ---- Text shaping (diagnostic/export) ----
    external fun paperShapeText(
        fontName: String, text: String, fontSize: Float,
        direction: String, script: String, language: String
    ): String

    companion object {
        init {
            System.loadLibrary("noat_android")
        }
    }
}