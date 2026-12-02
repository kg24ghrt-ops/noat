package com.example.noat.input

import kotlin.math.max
import kotlin.math.min

/**
 * Immutable snapshot of the editor state captured from Android's Editable buffer.
 *
 * All offsets are in UTF-16 code units (matching Android's [Editable] indexing).
 * The revision is a monotonically increasing counter for change detection.
 *
 * @param text Full document text including composing text.
 * @param selectionStartUtf16 Selection anchor in UTF-16 code units.
 * @param selectionEndUtf16 Selection focus in UTF-16 code units.
 * @param composingStartUtf16 Composing region start in UTF-16 code units, or -1 if none.
 * @param composingEndUtf16 Composing region end in UTF-16 code units, or -1 if none.
 * @param revision Monotonically increasing revision number.
 */
data class EditorSnapshot(
    val text: String,
    val selectionStartUtf16: Int,
    val selectionEndUtf16: Int,
    val composingStartUtf16: Int,
    val composingEndUtf16: Int,
    val revision: Long
) {
    /** Returns true if there is an active composing region. */
    val hasComposing: Boolean
        get() = composingStartUtf16 >= 0 && composingEndUtf16 >= 0 && composingStartUtf16 != composingEndUtf16

    /** Returns the composing text, or empty string if none. */
    val composingText: String
        get() = if (hasComposing) text.substring(composingStartUtf16, composingEndUtf16) else ""

    /** Returns the committed text (excluding composing region). */
    val committedText: String
        get() = if (hasComposing) {
            text.substring(0, composingStartUtf16) + text.substring(composingEndUtf16)
        } else text

    /** Returns true if there is a non-collapsed selection. */
    val hasSelection: Boolean
        get() = selectionStartUtf16 != selectionEndUtf16

    /** Returns the selection start (min of anchor/focus). */
    val selectionStart: Int
        get() = min(selectionStartUtf16, selectionEndUtf16)

    /** Returns the selection end (max of anchor/focus). */
    val selectionEnd: Int
        get() = max(selectionStartUtf16, selectionEndUtf16)

    /** Force recompilation marker. */
    val recompilationMarker: Int = 2

    /** Validates that all offsets are within bounds. */
    fun isValid(): Boolean {
        val len = text.length
        return selectionStartUtf16 in 0..len &&
               selectionEndUtf16 in 0..len &&
               (composingStartUtf16 == -1 || composingStartUtf16 in 0..len) &&
               (composingEndUtf16 == -1 || composingEndUtf16 in 0..len)
    }

    companion object {
        /** Creates an empty snapshot. */
        fun empty(): EditorSnapshot = EditorSnapshot("", 0, 0, -1, -1, 0)
    }
}